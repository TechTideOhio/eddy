use crate::ingest::JudgeVerdict;
use crate::spec::EddySpec;
use crate::stats::{rogan_gladen_estimator, wilson_score_interval, CusumDetector, WilsonInterval};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DriftSeverity {
    Ok,
    Warning,
    Page,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryDriftReport {
    pub category: String,
    pub sample_count: usize,
    pub passed_count: usize,
    pub failed_count: usize,
    pub raw_pass_rate: f64,
    pub calibrated_pass_rate: Option<f64>,
    pub baseline_pass_rate: f64,
    pub floor_pass_rate: Option<f64>,
    pub pass_rate_delta: f64,
    pub wilson_interval: WilsonInterval,
    pub cusum_statistic: f64,
    pub severity: DriftSeverity,
    pub is_drift: bool,
    pub alerts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftAnalysis {
    pub total_evaluated: usize,
    pub window_size: usize,
    pub overall_severity: DriftSeverity,
    pub has_critical_drift: bool,
    pub categories: BTreeMap<String, CategoryDriftReport>,
    pub summary_reasons: Vec<String>,
}

pub fn analyze_drift(spec: &EddySpec, verdicts: &[JudgeVerdict]) -> DriftAnalysis {
    let mut by_cat: BTreeMap<String, Vec<&JudgeVerdict>> = BTreeMap::new();
    for v in verdicts {
        by_cat.entry(v.category.clone()).or_default().push(v);
    }

    let mut cat_reports = BTreeMap::new();
    let mut overall_severity = DriftSeverity::Ok;
    let mut summary_reasons = Vec::new();

    for (cat_name, cat_verdicts) in &by_cat {
        let cat_spec = spec.category.get(cat_name);
        let baseline_pass = cat_spec.map(|c| c.baseline_pass_rate).unwrap_or(0.95);
        let baseline_fail = (1.0 - baseline_pass).max(0.0);
        let floor = cat_spec.and_then(|c| c.floor_pass_rate);
        let max_drop = cat_spec
            .and_then(|c| c.max_drop)
            .unwrap_or(spec.drift.max_drop);

        let window = if cat_verdicts.len() > spec.drift.window_size {
            &cat_verdicts[cat_verdicts.len() - spec.drift.window_size..]
        } else {
            cat_verdicts.as_slice()
        };

        let sample_count = window.len();
        let passed_count = window.iter().filter(|v| v.passed).count();
        let failed_count = sample_count.saturating_sub(passed_count);
        let raw_pass_rate = if sample_count > 0 {
            (passed_count as f64) / (sample_count as f64)
        } else {
            0.0
        };
        let raw_fail_rate = 1.0 - raw_pass_rate;

        // Optional Rogan-Gladen correction using judge TPR/TNR
        let calibrated_pass_rate = if let Some(cs) = cat_spec {
            if let (Some(tpr), Some(tnr)) = (cs.judge_tpr, cs.judge_tnr) {
                rogan_gladen_estimator(raw_fail_rate, tpr, tnr).map(|corr_fail| 1.0 - corr_fail)
            } else {
                None
            }
        } else {
            None
        };

        let eval_pass_rate = calibrated_pass_rate.unwrap_or(raw_pass_rate);
        let pass_rate_delta = eval_pass_rate - baseline_pass;

        let wilson = wilson_score_interval(passed_count, sample_count, spec.drift.wilson_z);

        // Run CUSUM
        let mut detector = CusumDetector::new(
            baseline_fail,
            spec.drift.cusum_k,
            spec.drift.cusum_h_warn,
            spec.drift.cusum_h_page,
        );

        for v in window {
            let fail_ind = if v.passed { 0.0 } else { 1.0 };
            detector.update(fail_ind);
        }

        let mut alerts = Vec::new();
        let mut cat_severity = DriftSeverity::Ok;

        // Check floor breach
        if let Some(fl) = floor {
            if eval_pass_rate < fl {
                cat_severity = DriftSeverity::Page;
                alerts.push(format!(
                    "CRITICAL: pass rate {:.1}% breached hard floor {:.1}%",
                    eval_pass_rate * 100.0,
                    fl * 100.0
                ));
            } else if wilson.upper < fl {
                cat_severity = cat_severity.max(DriftSeverity::Page);
                alerts.push(format!(
                    "CRITICAL: Wilson upper bound {:.1}% strictly below floor {:.1}%",
                    wilson.upper * 100.0,
                    fl * 100.0
                ));
            }
        }

        // Check max allowable drop
        if pass_rate_delta < -max_drop {
            let sev = if pass_rate_delta < -(max_drop * 1.5) {
                DriftSeverity::Page
            } else {
                DriftSeverity::Warning
            };
            cat_severity = cat_severity.max(sev);
            alerts.push(format!(
                "{}: pass rate dropped by {:.1}% vs baseline (limit: {:.1}%)",
                if sev == DriftSeverity::Page {
                    "CRITICAL"
                } else {
                    "WARNING"
                },
                (-pass_rate_delta) * 100.0,
                max_drop * 100.0
            ));
        }

        // Check CUSUM
        if detector.is_page() {
            cat_severity = cat_severity.max(DriftSeverity::Page);
            alerts.push(format!(
                "CRITICAL: CUSUM statistic S={:.2} exceeded page threshold h={:.2}",
                detector.current_s, spec.drift.cusum_h_page
            ));
        } else if detector.is_warning() {
            cat_severity = cat_severity.max(DriftSeverity::Warning);
            alerts.push(format!(
                "WARNING: CUSUM statistic S={:.2} exceeded warning threshold h={:.2}",
                detector.current_s, spec.drift.cusum_h_warn
            ));
        }

        let is_drift = cat_severity != DriftSeverity::Ok;
        if is_drift {
            summary_reasons.push(format!(
                "Category '{}' in state {:?}: {}",
                cat_name,
                cat_severity,
                alerts.join("; ")
            ));
        }

        overall_severity = overall_severity.max(cat_severity);

        cat_reports.insert(
            cat_name.clone(),
            CategoryDriftReport {
                category: cat_name.clone(),
                sample_count,
                passed_count,
                failed_count,
                raw_pass_rate,
                calibrated_pass_rate,
                baseline_pass_rate: baseline_pass,
                floor_pass_rate: floor,
                pass_rate_delta,
                wilson_interval: wilson,
                cusum_statistic: detector.current_s,
                severity: cat_severity,
                is_drift,
                alerts,
            },
        );
    }

    let has_critical_drift = overall_severity == DriftSeverity::Page;

    DriftAnalysis {
        total_evaluated: verdicts.len(),
        window_size: spec.drift.window_size,
        overall_severity,
        has_critical_drift,
        categories: cat_reports,
        summary_reasons,
    }
}
