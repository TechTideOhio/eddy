use crate::ingest::{JudgeVerdict, ShadowVerdict};
use crate::spec::EddySpec;
use crate::stats::{exact_mcnemar_test, McNemarResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ShadowError {
    #[error(
        "shadow candidate isolation violation: record {trace_id} was marked user_visible=true!"
    )]
    UserVisibleLeak { trace_id: String },
    #[error("paired trace mismatch: {0}")]
    DataMismatch(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShadowDecision {
    Promote,
    Hold,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryShadowDecision {
    pub category: String,
    pub paired_count: usize,
    pub live_pass_rate: f64,
    pub candidate_pass_rate: f64,
    pub pass_rate_delta: f64,
    pub mcnemar: McNemarResult,
    pub floor_pass_rate: Option<f64>,
    pub max_regression_delta: f64,
    pub decision: ShadowDecision,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowAnalysis {
    pub candidate_id: String,
    pub total_paired_traces: usize,
    pub user_isolation_verified: bool,
    pub overall_decision: ShadowDecision,
    pub categories: BTreeMap<String, CategoryShadowDecision>,
    pub summary_reasons: Vec<String>,
}

pub fn evaluate_shadow_candidate(
    spec: &EddySpec,
    live_verdicts: &[JudgeVerdict],
    shadow_verdicts: &[ShadowVerdict],
) -> Result<ShadowAnalysis, ShadowError> {
    // 1. Verify user isolation invariant
    if spec.shadow.enforce_user_isolated {
        for sv in shadow_verdicts {
            if sv.user_visible {
                return Err(ShadowError::UserVisibleLeak {
                    trace_id: sv.trace_id.clone(),
                });
            }
        }
    }

    let mut live_map: HashMap<String, &JudgeVerdict> = HashMap::new();
    for lv in live_verdicts {
        live_map.insert(lv.trace_id.clone(), lv);
    }

    // Group paired by category
    let mut paired_by_cat: BTreeMap<String, Vec<(&JudgeVerdict, &ShadowVerdict)>> = BTreeMap::new();
    for sv in shadow_verdicts {
        if let Some(lv) = live_map.get(&sv.trace_id) {
            paired_by_cat
                .entry(sv.category.clone())
                .or_default()
                .push((lv, sv));
        }
    }

    let mut cat_decisions = BTreeMap::new();
    let mut overall_decision = ShadowDecision::Promote;
    let mut summary_reasons = Vec::new();
    let mut total_paired = 0;

    for (cat_name, pairs) in paired_by_cat {
        let n = pairs.len();
        total_paired += n;

        let mut a_both_pass = 0;
        let mut b_regressions = 0;
        let mut c_improvements = 0;
        let mut d_both_fail = 0;

        let mut live_passes = 0;
        let mut candidate_passes = 0;

        for (lv, sv) in &pairs {
            if lv.passed {
                live_passes += 1;
            }
            if sv.passed {
                candidate_passes += 1;
            }

            match (lv.passed, sv.passed) {
                (true, true) => a_both_pass += 1,
                (true, false) => b_regressions += 1,
                (false, true) => c_improvements += 1,
                (false, false) => d_both_fail += 1,
            }
        }

        let live_rate = if n > 0 {
            (live_passes as f64) / (n as f64)
        } else {
            0.0
        };
        let cand_rate = if n > 0 {
            (candidate_passes as f64) / (n as f64)
        } else {
            0.0
        };
        let delta = cand_rate - live_rate;

        let mcnemar = exact_mcnemar_test(
            b_regressions,
            c_improvements,
            a_both_pass,
            d_both_fail,
            spec.shadow.mcnemar_alpha,
        );

        let cat_spec = spec.category.get(&cat_name);
        let floor = cat_spec.and_then(|c| c.floor_pass_rate);
        let max_reg_delta = cat_spec
            .and_then(|c| c.max_drop)
            .unwrap_or(spec.shadow.max_regression_delta);

        let mut reasons = Vec::new();
        let mut decision = ShadowDecision::Promote;

        // Check floor breach
        if let Some(fl) = floor {
            if cand_rate < fl {
                decision = ShadowDecision::Reject;
                reasons.push(format!(
                    "REJECT: candidate pass rate {:.1}% breached hard floor {:.1}%",
                    cand_rate * 100.0,
                    fl * 100.0
                ));
            }
        }

        // Check significant regression
        if mcnemar.significant && b_regressions > c_improvements {
            decision = ShadowDecision::Reject;
            reasons.push(format!(
                "REJECT: statistically significant regression detected (McNemar p={:.4} < {:.2}, {} regressions vs {} improvements)",
                mcnemar.p_value, spec.shadow.mcnemar_alpha, b_regressions, c_improvements
            ));
        } else if delta < -max_reg_delta {
            decision = ShadowDecision::Reject;
            reasons.push(format!(
                "REJECT: candidate pass rate dropped by {:.1}% vs live (limit: {:.1}%)",
                (-delta) * 100.0,
                max_reg_delta * 100.0
            ));
        } else if n < 15 {
            // Not enough evidence to confidently promote
            if decision != ShadowDecision::Reject {
                decision = ShadowDecision::Hold;
                reasons.push(format!(
                    "HOLD: insufficient sample size (n={} < 15) for confident promotion",
                    n
                ));
            }
        }

        if decision == ShadowDecision::Promote {
            reasons.push(format!(
                "PROMOTE: candidate pass rate {:.1}% meets criteria (delta: {:+.1}%)",
                cand_rate * 100.0,
                delta * 100.0
            ));
        }

        match decision {
            ShadowDecision::Reject => {
                overall_decision = ShadowDecision::Reject;
                summary_reasons.push(format!(
                    "Category '{cat_name}' REJECTED: {}",
                    reasons.join("; ")
                ));
            }
            ShadowDecision::Hold => {
                if overall_decision != ShadowDecision::Reject {
                    overall_decision = ShadowDecision::Hold;
                }
                summary_reasons.push(format!(
                    "Category '{cat_name}' HELD: {}",
                    reasons.join("; ")
                ));
            }
            ShadowDecision::Promote => {
                // keep current overall unless rejected/held
            }
        }

        cat_decisions.insert(
            cat_name.clone(),
            CategoryShadowDecision {
                category: cat_name,
                paired_count: n,
                live_pass_rate: live_rate,
                candidate_pass_rate: cand_rate,
                pass_rate_delta: delta,
                mcnemar,
                floor_pass_rate: floor,
                max_regression_delta: max_reg_delta,
                decision,
                reasons,
            },
        );
    }

    Ok(ShadowAnalysis {
        candidate_id: spec.shadow.candidate_id.clone(),
        total_paired_traces: total_paired,
        user_isolation_verified: true,
        overall_decision,
        categories: cat_decisions,
        summary_reasons,
    })
}
