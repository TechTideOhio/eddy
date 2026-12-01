#![forbid(unsafe_code)]

use clap::{Args, Parser, Subcommand};
use eddy::drift::{analyze_drift, DriftSeverity};
use eddy::economics::OnlineEvalEconomics;
use eddy::envelope::HarnessEnvelope;
use eddy::ingest::{load_shadow_verdicts, load_traces, load_verdicts, write_traces, JudgeVerdict};
use eddy::judge::{run_judge_pipeline, JudgeAdapter};
use eddy::lockfile::EddyLockfile;
use eddy::repo_audit::audit_repository;
use eddy::report::{
    generate_otel_spans, render_markdown_summary, render_mermaid_diagram, render_terminal_table,
};
use eddy::sample::sample_traces;
use eddy::shadow::{evaluate_shadow_candidate, ShadowDecision};
use eddy::spec::EddySpec;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(
    name = "eddy",
    about = "TideOS Eval Kit (Tool 13): Online evaluations in production with deterministic sampling, asynchronous judges, per-category drift alerting, and shadow deployments",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(about = "Initialize a starter eddy.toml specification")]
    Init(InitArgs),

    #[command(
        about = "Sample a percentage of live traffic traces deterministically by SHA-256 hash"
    )]
    Sample(SampleArgs),

    #[command(
        about = "Run asynchronous judges over sampled traces and generate sealed verdict ledger"
    )]
    Judge(JudgeArgs),

    #[command(
        about = "Detect online drift per failure category using CUSUM and Wilson score intervals"
    )]
    Drift(DriftArgs),

    #[command(
        about = "Replay and gate shadow candidate models/prompts on live production traffic"
    )]
    Shadow(ShadowArgs),

    #[command(
        about = "Render production evaluation report (table, Markdown summary, Mermaid, OTel)"
    )]
    Report(ReportArgs),

    #[command(about = "Generate a sha256-framed-v1 cryptographic lockfile")]
    Lock(LockArgs),

    #[command(about = "Verify lockfile cryptographic integrity against specification")]
    Verify(VerifyArgs),

    #[command(
        about = "Audit repository for Soft Factory hygiene, OSS governance, and zero em-dash compliance"
    )]
    Audit(AuditArgs),
}

#[derive(Args, Debug)]
pub struct InitArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub output: PathBuf,

    #[arg(short, long)]
    pub force: bool,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct SampleArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub traces: PathBuf,

    #[arg(short, long)]
    pub output: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct JudgeArgs {
    #[arg(short, long)]
    pub traces: PathBuf,

    #[arg(short, long, default_value = "verdicts.ledger.jsonl")]
    pub ledger: PathBuf,

    #[arg(long, default_value = "builtin")]
    pub mode: String,

    #[arg(long)]
    pub precomputed: Option<PathBuf>,

    #[arg(long, default_value_t = 4)]
    pub concurrency: usize,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct DriftArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub verdicts: Option<PathBuf>,

    #[arg(short, long)]
    pub traces: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ShadowArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub candidate: PathBuf,

    #[arg(short, long)]
    pub live: Option<PathBuf>,

    #[arg(short, long)]
    pub traces: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ReportArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub traces: Option<PathBuf>,

    #[arg(short, long)]
    pub candidate: Option<PathBuf>,

    #[arg(long, default_value = "table")]
    pub format: String,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct LockArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long, default_value = "eddy.lock.json")]
    pub output: PathBuf,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct VerifyArgs {
    #[arg(short, long, default_value = "eddy.toml")]
    pub spec: PathBuf,

    #[arg(short, long, default_value = "eddy.lock.json")]
    pub lock: PathBuf,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct AuditArgs {
    #[arg(default_value = ".")]
    pub root: PathBuf,

    #[arg(long)]
    pub json: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Commands::Init(args) => handle_init(args),
        Commands::Sample(args) => handle_sample(args),
        Commands::Judge(args) => handle_judge(args),
        Commands::Drift(args) => handle_drift(args),
        Commands::Shadow(args) => handle_shadow(args),
        Commands::Report(args) => handle_report(args),
        Commands::Lock(args) => handle_lock(args),
        Commands::Verify(args) => handle_verify(args),
        Commands::Audit(args) => handle_audit(args),
    }
}

fn handle_init(args: InitArgs) -> ExitCode {
    if args.output.exists() && !args.force {
        eprintln!(
            "Error: file '{}' already exists. Use --force to overwrite.",
            args.output.display()
        );
        return ExitCode::from(2);
    }

    let starter_toml = r#"[suite]
name = "softfactory-production-evals"
version = "0.1.0"
description = "Online production evaluations with deterministic sampling, drift alerting, and shadow deployments"

[sampling]
default_rate_bp = 1000 # 10.00%
salt = "softfactory-prod-v1"

[sampling.category_rates_bp]
retrieval = 2000 # 20.00% (oversample high-risk retrieval)
tool_use = 1500 # 15.00%
prompt_fidelity = 1000 # 10.00%

[drift]
window_size = 50
cusum_k = 0.02
cusum_h_warn = 1.5
cusum_h_page = 3.0
wilson_z = 1.96
max_drop = 0.05

[shadow]
candidate_id = "candidate-claude-3-7-sonnet"
model_tag = "claude-3-7-sonnet-20250219"
prompt_tag = "prompts-v2.4"
mcnemar_alpha = 0.05
max_regression_delta = 0.03
enforce_user_isolated = true

[category.retrieval]
baseline_pass_rate = 0.96
floor_pass_rate = 0.88
max_drop = 0.04
judge_tpr = 0.95
judge_tnr = 0.98
description = "Throughline Studio vector retrieval, chunk grounding, and RLS tenant isolation"

[category.tool_use]
baseline_pass_rate = 0.94
floor_pass_rate = 0.85
max_drop = 0.05
judge_tpr = 0.92
judge_tnr = 0.96
description = "Agent MCP tool call syntax, argument schemas, and permission firewalls"

[category.prompt_fidelity]
baseline_pass_rate = 0.92
floor_pass_rate = 0.80
max_drop = 0.06
judge_tpr = 0.90
judge_tnr = 0.95
description = "System prompt persona compliance, tone, formatting, and boundary adherence"

[economics]
daily_traffic_traces = 100000
judge_cost_per_eval_usd = 0.004
shadow_replay_cost_usd = 0.008
prevented_incident_cost_usd = 15000.0
"#;

    if let Err(e) = fs::write(&args.output, starter_toml) {
        eprintln!("Failed to write {}: {}", args.output.display(), e);
        return ExitCode::from(2);
    }

    if args.json {
        let env = HarnessEnvelope::success(
            format!("Initialized specification at {}", args.output.display()),
            vec![args.output.display().to_string()],
            serde_json::json!({ "path": args.output.display().to_string() }),
        );
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!(
            "Initialized starter eddy specification: {}",
            args.output.display()
        );
    }
    ExitCode::SUCCESS
}

fn handle_sample(args: SampleArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let traces = match load_traces(&args.traces) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Traces loading error: {e}");
            return ExitCode::from(2);
        }
    };

    let (sampled_records, summary) = sample_traces(&traces, &spec);

    let output_traces: Vec<_> = sampled_records.iter().map(|r| r.trace.clone()).collect();

    let mut artifacts = Vec::new();
    if let Some(out_path) = &args.output {
        if let Err(e) = write_traces(out_path, &output_traces) {
            eprintln!("Failed to write sampled traces: {e}");
            return ExitCode::from(2);
        }
        artifacts.push(out_path.display().to_string());
    }

    if args.json {
        let env = HarnessEnvelope::success(
            format!(
                "Sampled {} of {} traces ({:.2}% effective rate)",
                summary.sampled_traces, summary.total_traces, summary.effective_rate_percent
            ),
            artifacts,
            summary,
        );
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!(
            "Sampled {} / {} traces ({:.2}% effective rate) across {} categories",
            summary.sampled_traces,
            summary.total_traces,
            summary.effective_rate_percent,
            summary.categories.len()
        );
        for (cat, stat) in &summary.categories {
            println!(
                "  - Category {:<18}: {} / {} sampled (configured: {:.1}%, effective: {:.1}%, IPW: {:.2}x)",
                cat,
                stat.sampled,
                stat.total,
                (stat.rate_bp as f64) / 100.0,
                stat.effective_rate_percent,
                stat.ipw_weight
            );
        }
    }
    ExitCode::SUCCESS
}

fn handle_judge(args: JudgeArgs) -> ExitCode {
    let traces = match load_traces(&args.traces) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Traces loading error: {e}");
            return ExitCode::from(2);
        }
    };

    let adapter = if let Some(pre_path) = args.precomputed {
        let list = match load_verdicts(pre_path) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Precomputed verdicts error: {e}");
                return ExitCode::from(2);
            }
        };
        let map: HashMap<String, JudgeVerdict> =
            list.into_iter().map(|v| (v.trace_id.clone(), v)).collect();
        JudgeAdapter::Precomputed(map)
    } else {
        JudgeAdapter::BuiltinRules
    };

    let (ledger, summary) = match run_judge_pipeline(&traces, adapter, args.concurrency) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("Judge execution error: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = ledger.save_to_file(&args.ledger) {
        eprintln!("Failed to save ledger: {e}");
        return ExitCode::from(2);
    }

    if args.json {
        let env = HarnessEnvelope::success(
            format!(
                "Evaluated {} traces (pass rate: {:.1}%) and sealed ledger",
                summary.total_evaluated,
                summary.pass_rate * 100.0
            ),
            vec![args.ledger.display().to_string()],
            summary,
        );
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!(
            "Evaluated {} traces | Passed: {} | Failed: {} | Pass Rate: {:.1}%",
            summary.total_evaluated,
            summary.passed_count,
            summary.failed_count,
            summary.pass_rate * 100.0
        );
        println!("Sealed append-only ledger to: {}", args.ledger.display());
        println!("Ledger Head Merkle SHA-256: {}", summary.ledger_head_hash);
    }
    ExitCode::SUCCESS
}

fn handle_drift(args: DriftArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let verdicts = if let Some(v_path) = &args.verdicts {
        match load_verdicts(v_path) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Verdicts loading error: {e}");
                return ExitCode::from(2);
            }
        }
    } else if let Some(t_path) = &args.traces {
        let traces = match load_traces(t_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Traces loading error: {e}");
                return ExitCode::from(2);
            }
        };
        let (ledger, _) = match run_judge_pipeline(&traces, JudgeAdapter::BuiltinRules, 4) {
            Ok(res) => res,
            Err(e) => {
                eprintln!("Judge error: {e}");
                return ExitCode::from(2);
            }
        };
        ledger.entries.into_iter().map(|e| e.verdict).collect()
    } else {
        eprintln!("Error: either --verdicts or --traces must be provided.");
        return ExitCode::from(2);
    };

    let analysis = analyze_drift(&spec, &verdicts);

    if args.json {
        let status = match analysis.overall_severity {
            DriftSeverity::Ok => eddy::envelope::EnvelopeStatus::Success,
            DriftSeverity::Warning => eddy::envelope::EnvelopeStatus::Warning,
            DriftSeverity::Page => eddy::envelope::EnvelopeStatus::Error,
        };
        let env = eddy::envelope::HarnessEnvelope {
            status,
            summary: format!(
                "Online drift evaluation finished: overall severity {:?} across {} categories",
                analysis.overall_severity,
                analysis.categories.len()
            ),
            next_actions: if analysis.has_critical_drift {
                vec!["Trigger on-call page for failing category".to_string()]
            } else {
                Vec::new()
            },
            artifacts: Vec::new(),
            data: analysis.clone(),
        };
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        let table = render_terminal_table(Some(&analysis), None, None);
        println!("{table}");
        if analysis.has_critical_drift {
            eprintln!("\nALERT: Critical category drift detected! Escalating to on-call.");
        }
    }

    if analysis.has_critical_drift {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn handle_shadow(args: ShadowArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let shadow_verdicts = match load_shadow_verdicts(&args.candidate) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Shadow verdicts loading error: {e}");
            return ExitCode::from(2);
        }
    };

    let live_verdicts = if let Some(live_path) = &args.live {
        match load_verdicts(live_path) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Live verdicts loading error: {e}");
                return ExitCode::from(2);
            }
        }
    } else if let Some(t_path) = &args.traces {
        let traces = match load_traces(t_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Traces loading error: {e}");
                return ExitCode::from(2);
            }
        };
        let (ledger, _) = match run_judge_pipeline(&traces, JudgeAdapter::BuiltinRules, 4) {
            Ok(res) => res,
            Err(e) => {
                eprintln!("Judge error: {e}");
                return ExitCode::from(2);
            }
        };
        ledger.entries.into_iter().map(|e| e.verdict).collect()
    } else {
        eprintln!("Error: either --live or --traces must be provided.");
        return ExitCode::from(2);
    };

    let analysis = match evaluate_shadow_candidate(&spec, &live_verdicts, &shadow_verdicts) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Shadow evaluation failed: {e}");
            return ExitCode::from(2);
        }
    };

    if args.json {
        let status = match analysis.overall_decision {
            ShadowDecision::Promote => eddy::envelope::EnvelopeStatus::Success,
            ShadowDecision::Hold => eddy::envelope::EnvelopeStatus::Warning,
            ShadowDecision::Reject => eddy::envelope::EnvelopeStatus::Error,
        };
        let env = eddy::envelope::HarnessEnvelope {
            status,
            summary: format!(
                "Shadow candidate '{}' evaluation decision: {:?} (paired N={})",
                analysis.candidate_id, analysis.overall_decision, analysis.total_paired_traces
            ),
            next_actions: match analysis.overall_decision {
                ShadowDecision::Promote => {
                    vec!["Candidate safe to promote to user traffic".to_string()]
                }
                ShadowDecision::Hold => vec!["Collect additional traffic traces".to_string()],
                ShadowDecision::Reject => {
                    vec!["Do not promote candidate; investigate category regressions".to_string()]
                }
            },
            artifacts: Vec::new(),
            data: analysis.clone(),
        };
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        let table = render_terminal_table(None, Some(&analysis), None);
        println!("{table}");
    }

    match analysis.overall_decision {
        ShadowDecision::Promote => ExitCode::SUCCESS,
        ShadowDecision::Hold => ExitCode::SUCCESS,
        ShadowDecision::Reject => ExitCode::from(1),
    }
}

fn handle_report(args: ReportArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let traces = if let Some(t_path) = &args.traces {
        match load_traces(t_path) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("Traces loading error: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };

    let (sampled_records, sample_summary) = traces
        .as_ref()
        .map(|t| sample_traces(t, &spec))
        .map(|(r, s)| (Some(r), Some(s)))
        .unwrap_or((None, None));

    let drift_analysis = if let Some(records) = &sampled_records {
        let sampled_traces: Vec<_> = records.iter().map(|r| r.trace.clone()).collect();
        let (ledger, _) =
            run_judge_pipeline(&sampled_traces, JudgeAdapter::BuiltinRules, 4).unwrap_or_default();
        let verdicts: Vec<_> = ledger.entries.into_iter().map(|e| e.verdict).collect();
        Some(analyze_drift(&spec, &verdicts))
    } else {
        None
    };

    let shadow_analysis = if let (Some(cand_path), Some(records)) =
        (&args.candidate, &sampled_records)
    {
        if let Ok(shadow_v) = load_shadow_verdicts(cand_path) {
            let sampled_traces: Vec<_> = records.iter().map(|r| r.trace.clone()).collect();
            let (ledger, _) = run_judge_pipeline(&sampled_traces, JudgeAdapter::BuiltinRules, 4)
                .unwrap_or_default();
            let live_v: Vec<_> = ledger.entries.into_iter().map(|e| e.verdict).collect();
            evaluate_shadow_candidate(&spec, &live_v, &shadow_v).ok()
        } else {
            None
        }
    } else {
        None
    };

    let drifting_cats = drift_analysis
        .as_ref()
        .map(|d| {
            d.categories
                .values()
                .filter(|c| c.severity != DriftSeverity::Ok)
                .count()
        })
        .unwrap_or(0);

    let total_n = traces.as_ref().map(|t| t.len()).unwrap_or(100);
    let sampled_n = sample_summary
        .as_ref()
        .map(|s| s.sampled_traces)
        .unwrap_or(10);
    let econ = OnlineEvalEconomics::calculate(&spec, sampled_n, total_n, drifting_cats);

    match args.format.to_lowercase().as_str() {
        "markdown" | "md" => {
            let md = render_markdown_summary(
                sample_summary.as_ref(),
                drift_analysis.as_ref(),
                shadow_analysis.as_ref(),
                Some(&econ),
            );
            println!("{md}");
        }
        "mermaid" => {
            if let Some(d) = &drift_analysis {
                let diag = render_mermaid_diagram(d, shadow_analysis.as_ref());
                println!("{diag}");
            } else {
                println!("No drift analysis available for diagram.");
            }
        }
        "otel" => {
            if let Some(d) = &drift_analysis {
                let spans = generate_otel_spans(d, shadow_analysis.as_ref());
                println!(
                    "{}",
                    serde_json::to_string_pretty(&spans).unwrap_or_default()
                );
            } else {
                println!("[]");
            }
        }
        _ => {
            let table = render_terminal_table(
                drift_analysis.as_ref(),
                shadow_analysis.as_ref(),
                Some(&econ),
            );
            println!("{table}");
        }
    }

    ExitCode::SUCCESS
}

fn handle_lock(args: LockArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let lockfile = match EddyLockfile::create(&args.spec, &spec) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Lockfile creation error: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = lockfile.save_to_file(&args.output) {
        eprintln!("Failed to save lockfile: {e}");
        return ExitCode::from(2);
    }

    if args.json {
        let env = HarnessEnvelope::success(
            format!("Locked specification to {}", args.output.display()),
            vec![args.output.display().to_string()],
            lockfile,
        );
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!(
            "Generated cryptographic lockfile: {}",
            args.output.display()
        );
        println!("Overall Lock Digest: {}", lockfile.overall_lock_digest);
    }
    ExitCode::SUCCESS
}

fn handle_verify(args: VerifyArgs) -> ExitCode {
    let spec = match EddySpec::from_file(&args.spec) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Spec error: {e}");
            return ExitCode::from(2);
        }
    };

    let lockfile = match EddyLockfile::load_from_file(&args.lock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Lockfile load error: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = lockfile.verify(&args.spec, &spec) {
        eprintln!("Lockfile verification failed: {e}");
        if args.json {
            let env = HarnessEnvelope::error(
                format!("Verification failed: {e}"),
                vec!["Re-lock specification with `eddy lock`".to_string()],
                vec![args.lock.display().to_string()],
                serde_json::json!({ "verified": false, "error": e.to_string() }),
            );
            println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
        }
        return ExitCode::from(1);
    }

    if args.json {
        let env = HarnessEnvelope::success(
            "Cryptographic lockfile verified successfully",
            vec![args.lock.display().to_string()],
            serde_json::json!({ "verified": true, "overall_digest": lockfile.overall_lock_digest }),
        );
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!(
            "Lockfile {} is cryptographically verified against {}",
            args.lock.display(),
            args.spec.display()
        );
    }
    ExitCode::SUCCESS
}

fn handle_audit(args: AuditArgs) -> ExitCode {
    let report = audit_repository(&args.root);

    if args.json {
        let status = if report.passed {
            eddy::envelope::EnvelopeStatus::Success
        } else {
            eddy::envelope::EnvelopeStatus::Error
        };
        let env = eddy::envelope::HarnessEnvelope {
            status,
            summary: format!(
                "Repository hygiene audit: {} of {} gates passed",
                report.passed_gates, report.total_gates
            ),
            next_actions: if report.passed {
                Vec::new()
            } else {
                vec!["Fix failing repository hygiene gates".to_string()]
            },
            artifacts: Vec::new(),
            data: report.clone(),
        };
        println!("{}", serde_json::to_string_pretty(&env).unwrap_or_default());
    } else {
        println!("============================================================");
        println!("               SOFT FACTORY REPO HYGIENE AUDIT              ");
        println!("============================================================");
        for gate in &report.gates {
            let mark = if gate.passed { "[PASS]" } else { "[FAIL]" };
            println!("{:<6} {:<45} : {}", mark, gate.name, gate.details);
        }
        println!("------------------------------------------------------------");
        println!(
            "Result: {} / {} gates passed ({})\n",
            report.passed_gates,
            report.total_gates,
            if report.passed {
                "COMPLIANT"
            } else {
                "NON-COMPLIANT"
            }
        );
    }

    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
