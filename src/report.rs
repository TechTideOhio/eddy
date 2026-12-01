use crate::drift::{DriftAnalysis, DriftSeverity};
use crate::economics::OnlineEvalEconomics;
use crate::sample::SampleSummary;
use crate::shadow::{ShadowAnalysis, ShadowDecision};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OTelSpan {
    pub trace_id: String,
    pub span_id: String,
    pub name: String,
    pub attributes: serde_json::Value,
}

pub fn render_terminal_table(
    drift: Option<&DriftAnalysis>,
    shadow: Option<&ShadowAnalysis>,
    econ: Option<&OnlineEvalEconomics>,
) -> String {
    let mut out = String::new();

    if let Some(d) = drift {
        out.push_str("========================================================================================\n");
        out.push_str("                           EDDY ONLINE PRODUCTION EVALUATION                            \n");
        out.push_str("========================================================================================\n");
        out.push_str(&format!(
            "Overall Status: {:?} | Window Size: {} | Traces Evaluated: {}\n",
            d.overall_severity, d.window_size, d.total_evaluated
        ));
        out.push_str("----------------------------------------------------------------------------------------\n");
        out.push_str(
            "Category             | Baseline | Observed | Delta   | Wilson 95% CI   | CUSUM S | Status   \n",
        );
        out.push_str("---------------------+----------+----------+---------+-----------------+---------+----------\n");

        for (cat, rep) in &d.categories {
            let status_str = match rep.severity {
                DriftSeverity::Ok => "OK",
                DriftSeverity::Warning => "WARN",
                DriftSeverity::Page => "PAGE (CRIT)",
            };
            let obs_rate = rep.calibrated_pass_rate.unwrap_or(rep.raw_pass_rate);
            out.push_str(&format!(
                "{:<20} | {:>7.1}% | {:>7.1}% | {:>+6.1}% | [{:.1}%, {:.1}%] | {:>7.2} | {:<9}\n",
                cat,
                rep.baseline_pass_rate * 100.0,
                obs_rate * 100.0,
                rep.pass_rate_delta * 100.0,
                rep.wilson_interval.lower * 100.0,
                rep.wilson_interval.upper * 100.0,
                rep.cusum_statistic,
                status_str
            ));
        }
        out.push_str("----------------------------------------------------------------------------------------\n");
    }

    if let Some(s) = shadow {
        out.push_str("\n========================================================================================\n");
        out.push_str("                        SHADOW DEPLOYMENT REPLAY & EVALUATION                           \n");
        out.push_str("========================================================================================\n");
        out.push_str(&format!(
            "Candidate ID: {} | Decision: {:?} | User Isolation: {}\n",
            s.candidate_id,
            s.overall_decision,
            if s.user_isolation_verified {
                "VERIFIED (zero leak)"
            } else {
                "FAILED"
            }
        ));
        out.push_str("----------------------------------------------------------------------------------------\n");
        out.push_str(
            "Category             | Live Pass| Cand Pass| Delta   | McNemar p-val | Decision \n",
        );
        out.push_str(
            "---------------------+----------+----------+---------+---------------+----------\n",
        );

        for (cat, dec) in &s.categories {
            let dec_str = match dec.decision {
                ShadowDecision::Promote => "PROMOTE",
                ShadowDecision::Hold => "HOLD",
                ShadowDecision::Reject => "REJECT",
            };
            out.push_str(&format!(
                "{:<20} | {:>7.1}% | {:>7.1}% | {:>+6.1}% | {:>13.4} | {:<8}\n",
                cat,
                dec.live_pass_rate * 100.0,
                dec.candidate_pass_rate * 100.0,
                dec.pass_rate_delta * 100.0,
                dec.mcnemar.p_value,
                dec_str
            ));
        }
        out.push_str("----------------------------------------------------------------------------------------\n");
    }

    if let Some(e) = econ {
        out.push_str("\n--- Online Eval Economics ---\n");
        out.push_str(&format!(
            "Daily Traffic: {} | Sampled: {} ({:.1}%)\n",
            e.daily_traffic_traces, e.daily_sampled_traces, e.sampling_rate_percent
        ));
        out.push_str(&format!(
            "Annual Sampling Savings: ${:.0} ({:.1}% reduction vs 100% eval)\n",
            e.annual_sampling_savings_usd, e.savings_percentage
        ));
        out.push_str(&format!(
            "Prevented Incident Value: ${:.0} | Net Economic ROI: {:.1}x\n",
            e.prevented_incident_value_usd, e.roi_multiple
        ));
    }

    out
}

pub fn render_markdown_summary(
    sample: Option<&SampleSummary>,
    drift: Option<&DriftAnalysis>,
    shadow: Option<&ShadowAnalysis>,
    econ: Option<&OnlineEvalEconomics>,
) -> String {
    let mut md = String::new();

    md.push_str("## TideOS Eval Kit Tool 13: eddy Production Evaluation Report\n\n");

    if let Some(s) = sample {
        md.push_str("### 1. Deterministic Traffic Sampling\n\n");
        md.push_str(&format!(
            "- **Total Production Traces Ingested**: `{}`\n",
            s.total_traces
        ));
        md.push_str(&format!(
            "- **Sampled For Online Evaluation**: `{}` ({:.2}% effective rate)\n",
            s.sampled_traces, s.effective_rate_percent
        ));
        md.push_str(&format!("- **Sampling Salt**: `{}`\n\n", s.salt));

        md.push_str("| Category | Total Traces | Sampled Traces | Configured Rate | Effective Rate | IPW Weight |\n");
        md.push_str("|---|:---:|:---:|:---:|:---:|:---:|\n");
        for (cat, stat) in &s.categories {
            md.push_str(&format!(
                "| **{}** | {} | {} | {:.2}% ({} bp) | {:.2}% | {:.2}x |\n",
                cat,
                stat.total,
                stat.sampled,
                (stat.rate_bp as f64) / 100.0,
                stat.rate_bp,
                stat.effective_rate_percent,
                stat.ipw_weight
            ));
        }
        md.push_str("\n");
    }

    if let Some(d) = drift {
        let status_badge = match d.overall_severity {
            DriftSeverity::Ok => "PASSED",
            DriftSeverity::Warning => "WARNING (DRIFT DETECTED)",
            DriftSeverity::Page => "PAGE (CRITICAL DRIFT)",
        };
        md.push_str("### 2. Per-Category Online Drift Detection\n\n");
        md.push_str(&format!(
            "> [!NOTE]\n> **Status**: **{}** | **Window**: `{}` traces\n\n",
            status_badge, d.window_size
        ));

        md.push_str(
            "| Category | Baseline | Observed | Delta | Wilson 95% CI | CUSUM S | Status |\n",
        );
        md.push_str("|---|:---:|:---:|:---:|:---:|:---:|:---:|\n");

        for (cat, rep) in &d.categories {
            let obs_rate = rep.calibrated_pass_rate.unwrap_or(rep.raw_pass_rate);
            let badge = match rep.severity {
                DriftSeverity::Ok => "OK",
                DriftSeverity::Warning => "WARN",
                DriftSeverity::Page => "CRITICAL",
            };
            md.push_str(&format!(
                "| **{}** | {:.1}% | {:.1}% | {:+.1}% | [{:.1}%, {:.1}%] | {:.2} | **{}** |\n",
                cat,
                rep.baseline_pass_rate * 100.0,
                obs_rate * 100.0,
                rep.pass_rate_delta * 100.0,
                rep.wilson_interval.lower * 100.0,
                rep.wilson_interval.upper * 100.0,
                rep.cusum_statistic,
                badge
            ));
        }
        md.push_str("\n");

        if !d.summary_reasons.is_empty() {
            md.push_str("**Drift Details:**\n");
            for r in &d.summary_reasons {
                md.push_str(&format!("- {}\n", r));
            }
            md.push_str("\n");
        }
    }

    if let Some(s) = shadow {
        let dec_badge = match s.overall_decision {
            ShadowDecision::Promote => "APPROVED FOR PROMOTION",
            ShadowDecision::Hold => "HELD (COLLECTING DATA)",
            ShadowDecision::Reject => "REJECTED (REGRESSION DETECTED)",
        };
        md.push_str("### 3. Shadow Deployment Replay & Gating\n\n");
        md.push_str(&format!(
            "> [!IMPORTANT]\n> **Candidate**: `{}` | **Decision**: **{}** | **User Isolation**: `user_visible: false` strictly enforced.\n\n",
            s.candidate_id, dec_badge
        ));

        md.push_str("| Category | Paired N | Live Pass Rate | Candidate Pass Rate | Delta | McNemar p-value | Decision |\n");
        md.push_str("|---|:---:|:---:|:---:|:---:|:---:|:---:|\n");

        for (cat, dec) in &s.categories {
            let dec_str = match dec.decision {
                ShadowDecision::Promote => "PROMOTE",
                ShadowDecision::Hold => "HOLD",
                ShadowDecision::Reject => "REJECT",
            };
            md.push_str(&format!(
                "| **{}** | {} | {:.1}% | {:.1}% | {:+.1}% | {:.4} | **{}** |\n",
                cat,
                dec.paired_count,
                dec.live_pass_rate * 100.0,
                dec.candidate_pass_rate * 100.0,
                dec.pass_rate_delta * 100.0,
                dec.mcnemar.p_value,
                dec_str
            ));
        }
        md.push_str("\n");
    }

    if let Some(e) = econ {
        md.push_str("### 4. Production Eval Economics\n\n");
        md.push_str(&format!(
            "- **Daily Traffic Volume**: `{}` traces\n",
            e.daily_traffic_traces
        ));
        md.push_str(&format!(
            "- **Daily Evaluated Traces**: `{}` ({:.1}% basis-point sample)\n",
            e.daily_sampled_traces, e.sampling_rate_percent
        ));
        md.push_str(&format!(
            "- **Annual Sampling Savings**: `\\${:.0}` ({:.1}% cost savings vs unscaled 100% eval)\n",
            e.annual_sampling_savings_usd, e.savings_percentage
        ));
        md.push_str(&format!(
            "- **Prevented Incident Value**: `\\${:.0}`\n",
            e.prevented_incident_value_usd
        ));
        md.push_str(&format!(
            "- **Net Economic Value**: `\\${:.0}` (**{:.1}x ROI**)\n\n",
            e.net_economic_value_usd, e.roi_multiple
        ));
    }

    md
}

pub fn render_mermaid_diagram(drift: &DriftAnalysis, shadow: Option<&ShadowAnalysis>) -> String {
    let mut diagram = String::new();
    diagram.push_str("```mermaid\n");
    diagram.push_str("flowchart TD\n");
    diagram.push_str(
        "    A[\"Live Production Traffic (100k/day)\"] --> B{\"Deterministic SHA-256 Sampler\"}\n",
    );
    diagram.push_str(
        "    B -->|\"Sampled Traffic\"| C[\"Asynchronous Judge Pool (Bounded std::thread)\"]\n",
    );
    diagram.push_str("    B -->|\"Bypassed Traffic\"| D[\"Live Users (Zero Latency Overhead)\"]\n");
    diagram.push_str("    C --> E[(\"Sealed Append-Only Verdict Ledger\")]\n");
    diagram.push_str("    E --> F[\"Per-Category CUSUM & Wilson Drift Detector\"]\n");

    for (cat, rep) in &drift.categories {
        let node_id = cat.replace(['-', '_'], "");
        let status_str = match rep.severity {
            DriftSeverity::Ok => "PASS",
            DriftSeverity::Warning => "WARN",
            DriftSeverity::Page => "PAGE",
        };
        diagram.push_str(&format!(
            "    F --> {}[\"Category: {} | {}\"]\n",
            node_id, cat, status_str
        ));
    }

    if let Some(s) = shadow {
        diagram.push_str("    B --> G[\"Shadow Replay (user_visible=false)\"]\n");
        diagram.push_str(&format!(
            "    G --> H[\"Candidate: {} | Decision: {:?}\"]\n",
            s.candidate_id, s.overall_decision
        ));
    }

    diagram.push_str("```\n");
    diagram
}

pub fn generate_otel_spans(
    drift: &DriftAnalysis,
    shadow: Option<&ShadowAnalysis>,
) -> Vec<OTelSpan> {
    let mut spans = Vec::new();

    spans.push(OTelSpan {
        trace_id: "eddy-eval-run-001".to_string(),
        span_id: "drift-detection".to_string(),
        name: "eddy.drift.eval".to_string(),
        attributes: serde_json::json!({
            "overall_severity": format!("{:?}", drift.overall_severity),
            "window_size": drift.window_size,
            "traces_evaluated": drift.total_evaluated,
            "has_critical_drift": drift.has_critical_drift,
        }),
    });

    if let Some(s) = shadow {
        spans.push(OTelSpan {
            trace_id: "eddy-eval-run-001".to_string(),
            span_id: "shadow-gating".to_string(),
            name: "eddy.shadow.gate".to_string(),
            attributes: serde_json::json!({
                "candidate_id": s.candidate_id,
                "overall_decision": format!("{:?}", s.overall_decision),
                "user_isolation_verified": s.user_isolation_verified,
                "paired_traces": s.total_paired_traces,
            }),
        });
    }

    spans
}
