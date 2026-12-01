#![allow(clippy::unwrap_used)]
#![allow(clippy::float_cmp)]

use eddy::drift::{analyze_drift, DriftSeverity};
use eddy::ingest::{load_shadow_verdicts, load_traces, JudgeVerdict};
use eddy::judge::{run_judge_pipeline, JudgeAdapter};
use eddy::ledger::VerdictLedger;
use eddy::lockfile::EddyLockfile;
use eddy::repo_audit::audit_repository;
use eddy::sample::{compute_hash_bucket, is_sampled, sample_traces};
use eddy::shadow::{evaluate_shadow_candidate, ShadowDecision};
use eddy::spec::EddySpec;
use eddy::stats::{
    exact_mcnemar_test, rogan_gladen_estimator, wilson_score_interval, CusumDetector,
};
use std::path::Path;

#[test]
fn test_deterministic_sampler() {
    let salt = "test-salt-abc";
    let trace_id = "trace-00123";

    let bucket1 = compute_hash_bucket(salt, trace_id);
    let bucket2 = compute_hash_bucket(salt, trace_id);
    assert_eq!(
        bucket1, bucket2,
        "Hash bucket must be strictly deterministic"
    );

    let (sampled_100, _) = is_sampled(salt, trace_id, 10000);
    assert!(sampled_100, "10000 bp must always sample");

    let (sampled_0, _) = is_sampled(salt, trace_id, 0);
    assert!(!sampled_0, "0 bp must never sample");
}

#[test]
fn test_sample_dataset_and_ipw() {
    let spec_path = Path::new("packs/softfactory.toml");
    let spec = EddySpec::from_file(spec_path).expect("Failed to load spec");

    let traces_path = Path::new("packs/fixtures/production_traces_clean.jsonl");
    let traces = load_traces(traces_path).expect("Failed to load traces");

    let (sampled, summary) = sample_traces(&traces, &spec);
    assert_eq!(summary.total_traces, traces.len());
    assert!(!sampled.is_empty(), "Should sample traces");

    for s in &sampled {
        assert!(s.rate_bp > 0);
        assert!(s.ipw_weight > 0.0);
        let expected_ipw = 10000.0 / (s.rate_bp as f64);
        assert!((s.ipw_weight - expected_ipw).abs() < 1e-6);
    }
}

#[test]
fn test_verdict_ledger_merkle_chain_and_tamper() {
    let mut ledger = VerdictLedger::new();

    let v1 = JudgeVerdict {
        trace_id: "t1".to_string(),
        category: "retrieval".to_string(),
        passed: true,
        score: 1.0,
        confidence: 0.99,
        reasoning: "OK".to_string(),
        judge_id: "judge-1".to_string(),
        latency_ms: 10,
        timestamp: "2026-11-04T08:00:00Z".to_string(),
    };
    let v2 = JudgeVerdict {
        trace_id: "t2".to_string(),
        category: "tool_use".to_string(),
        passed: true,
        score: 1.0,
        confidence: 0.95,
        reasoning: "OK".to_string(),
        judge_id: "judge-1".to_string(),
        latency_ms: 12,
        timestamp: "2026-11-04T08:01:00Z".to_string(),
    };

    ledger.append(v1);
    ledger.append(v2);

    assert_eq!(ledger.entries.len(), 2);
    assert!(
        ledger.verify().is_ok(),
        "Untampered ledger must pass verification"
    );

    // Tamper with first entry verdict
    ledger.entries[0].verdict.passed = false;
    assert!(
        ledger.verify().is_err(),
        "Tampered ledger must fail verification"
    );
}

#[test]
fn test_cusum_and_wilson_statistics() {
    let mut cusum = CusumDetector::new(0.04, 0.02, 1.2, 2.5);

    // Stream 10 passing traces
    for _ in 0..10 {
        cusum.update(0.0);
    }
    assert_eq!(cusum.current_s, 0.0);
    assert!(!cusum.is_warning());
    assert!(!cusum.is_page());

    // Stream consecutive failures
    for _ in 0..5 {
        cusum.update(1.0);
    }
    assert!(cusum.current_s > 0.0);
    assert!(
        cusum.is_page(),
        "Consecutive failures must trigger CUSUM page alert"
    );

    let wilson = wilson_score_interval(95, 100, 1.96);
    assert!(wilson.point > 0.94 && wilson.point < 0.96);
    assert!(wilson.lower < wilson.point);
    assert!(wilson.upper > wilson.point);
}

#[test]
fn test_rogan_gladen_estimator() {
    let observed_fail = 0.10;
    let tpr = 0.90; // Sensitivity
    let tnr = 0.95; // Specificity

    let corrected = rogan_gladen_estimator(observed_fail, tpr, tnr);
    assert!(corrected.is_some());
    let val = corrected.unwrap();
    // True failure rate = (0.10 - 0.05) / (0.90 + 0.95 - 1.0) = 0.05 / 0.85 = ~0.0588
    assert!((val - 0.0588).abs() < 0.01);
}

#[test]
fn test_exact_mcnemar_paired() {
    // 0 regressions, 0 improvements
    let res_no_diff = exact_mcnemar_test(0, 0, 50, 0, 0.05);
    assert_eq!(res_no_diff.p_value, 1.0);
    assert!(!res_no_diff.significant);

    // 15 regressions, 1 improvement (strong regression)
    let res_reg = exact_mcnemar_test(15, 1, 40, 2, 0.05);
    assert!(res_reg.significant);
    assert!(res_reg.p_value < 0.01);
}

#[test]
fn test_online_drift_clean_vs_drifting() {
    let spec_path = Path::new("packs/softfactory.toml");
    let spec = EddySpec::from_file(spec_path).expect("Failed to load spec");

    // 1. Clean traces
    let clean_traces = load_traces("packs/fixtures/production_traces_clean.jsonl").unwrap();
    let (ledger_clean, _) =
        run_judge_pipeline(&clean_traces, JudgeAdapter::BuiltinRules, 4).unwrap();
    let verdicts_clean: Vec<_> = ledger_clean
        .entries
        .into_iter()
        .map(|e| e.verdict)
        .collect();
    let drift_clean = analyze_drift(&spec, &verdicts_clean);
    assert_eq!(drift_clean.overall_severity, DriftSeverity::Ok);
    assert!(!drift_clean.has_critical_drift);

    // 2. Drifting traces (retrieval drops from 96% down to ~70%)
    let drift_traces = load_traces("packs/fixtures/production_traces_drifting.jsonl").unwrap();
    let (ledger_drift, _) =
        run_judge_pipeline(&drift_traces, JudgeAdapter::BuiltinRules, 4).unwrap();
    let verdicts_drift: Vec<_> = ledger_drift
        .entries
        .into_iter()
        .map(|e| e.verdict)
        .collect();
    let drift_result = analyze_drift(&spec, &verdicts_drift);
    assert_eq!(drift_result.overall_severity, DriftSeverity::Page);
    assert!(drift_result.has_critical_drift);

    let ret_report = drift_result.categories.get("retrieval").unwrap();
    assert_eq!(ret_report.severity, DriftSeverity::Page);
}

#[test]
fn test_shadow_deployment_isolation_and_gating() {
    let spec_path = Path::new("packs/softfactory.toml");
    let spec = EddySpec::from_file(spec_path).expect("Failed to load spec");

    let clean_traces = load_traces("packs/fixtures/production_traces_clean.jsonl").unwrap();
    let (ledger_clean, _) =
        run_judge_pipeline(&clean_traces, JudgeAdapter::BuiltinRules, 4).unwrap();
    let live_verdicts: Vec<_> = ledger_clean
        .entries
        .into_iter()
        .map(|e| e.verdict)
        .collect();

    // 1. Healthy candidate
    let shadow_healthy =
        load_shadow_verdicts("packs/fixtures/candidate_shadow_verdicts.jsonl").unwrap();
    let decision_healthy =
        evaluate_shadow_candidate(&spec, &live_verdicts, &shadow_healthy).unwrap();
    assert_eq!(decision_healthy.overall_decision, ShadowDecision::Promote);

    // 2. Regressing candidate
    let shadow_reg =
        load_shadow_verdicts("packs/fixtures/candidate_shadow_regressing.jsonl").unwrap();
    let decision_reg = evaluate_shadow_candidate(&spec, &live_verdicts, &shadow_reg).unwrap();
    assert_eq!(decision_reg.overall_decision, ShadowDecision::Reject);

    // 3. Leaked candidate (user_visible=true)
    let shadow_leaked =
        load_shadow_verdicts("packs/fixtures/candidate_shadow_leaked.jsonl").unwrap();
    let leak_err = evaluate_shadow_candidate(&spec, &live_verdicts, &shadow_leaked);
    assert!(
        leak_err.is_err(),
        "Must reject candidate that leaks to user"
    );
}

#[test]
fn test_lockfile_generation_and_verification() {
    let spec_path = Path::new("packs/softfactory.toml");
    let spec = EddySpec::from_file(spec_path).expect("Failed to load spec");

    let lockfile = EddyLockfile::create(spec_path, &spec).expect("Failed to create lockfile");
    assert_eq!(lockfile.lock_version, "sha256-framed-v1");
    assert_eq!(lockfile.suite_name, "softfactory-production-evals");

    assert!(lockfile.verify(spec_path, &spec).is_ok());

    // Tamper test: modify spec baseline
    let mut tampered_spec = spec.clone();
    tampered_spec
        .category
        .get_mut("retrieval")
        .unwrap()
        .baseline_pass_rate = 0.50;
    assert!(lockfile.verify(spec_path, &tampered_spec).is_err());
}

#[test]
fn test_repo_hygiene_audit() {
    let report = audit_repository(".");
    assert!(
        report.passed,
        "Repository must satisfy all 8 Soft Factory hygiene gates"
    );
    assert_eq!(report.passed_gates, 8);
    assert_eq!(report.total_gates, 8);
}
