use crate::ingest::{JudgeVerdict, ProductionTrace};
use crate::ledger::VerdictLedger;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Instant;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JudgeError {
    #[error("judge execution failed for trace {trace_id}: {message}")]
    Execution { trace_id: String, message: String },
    #[error("judge subprocess io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("judge output parsing error: {0}")]
    Parse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JudgeRunSummary {
    pub total_evaluated: usize,
    pub passed_count: usize,
    pub failed_count: usize,
    pub pass_rate: f64,
    pub avg_latency_ms: f64,
    pub ledger_head_hash: String,
}

pub enum JudgeAdapter {
    Precomputed(HashMap<String, JudgeVerdict>),
    Subprocess {
        command: String,
        timeout_ms: u64,
        max_retries: usize,
    },
    BuiltinRules,
}

pub fn run_judge_pipeline(
    traces: &[ProductionTrace],
    adapter: JudgeAdapter,
    concurrency: usize,
) -> Result<(VerdictLedger, JudgeRunSummary), JudgeError> {
    let mut ledger = VerdictLedger::new();

    let verdicts = match adapter {
        JudgeAdapter::Precomputed(map) => {
            let mut list = Vec::new();
            for t in traces {
                if let Some(v) = map.get(&t.trace_id) {
                    list.push(v.clone());
                } else {
                    // Default fallback verdict
                    list.push(JudgeVerdict {
                        trace_id: t.trace_id.clone(),
                        category: t.category.clone(),
                        passed: t.output.is_some(),
                        score: if t.output.is_some() { 1.0 } else { 0.0 },
                        confidence: 1.0,
                        reasoning: "Fallback verdict: output present check".to_string(),
                        judge_id: "eddy-precomputed-fallback".to_string(),
                        latency_ms: 1,
                        timestamp: t.timestamp.clone(),
                    });
                }
            }
            list
        }
        JudgeAdapter::BuiltinRules => {
            let mut list = Vec::new();
            for t in traces {
                let passed = evaluate_builtin(t);
                list.push(JudgeVerdict {
                    trace_id: t.trace_id.clone(),
                    category: t.category.clone(),
                    passed,
                    score: if passed { 1.0 } else { 0.0 },
                    confidence: 0.95,
                    reasoning: if passed {
                        "Built-in rule: trace contains valid output without error payload"
                            .to_string()
                    } else {
                        "Built-in rule: trace contains error or missing output".to_string()
                    },
                    judge_id: "eddy-builtin-rules".to_string(),
                    latency_ms: 2,
                    timestamp: t.timestamp.clone(),
                });
            }
            list
        }
        JudgeAdapter::Subprocess {
            command,
            timeout_ms: _,
            max_retries,
        } => run_subprocess_pool(traces, &command, concurrency, max_retries)?,
    };

    let mut total_latency = 0;
    let mut passed_count = 0;

    for v in &verdicts {
        if v.passed {
            passed_count += 1;
        }
        total_latency += v.latency_ms;
        ledger.append(v.clone());
    }

    let total = verdicts.len();
    let pass_rate = if total > 0 {
        (passed_count as f64) / (total as f64)
    } else {
        0.0
    };
    let avg_latency = if total > 0 {
        (total_latency as f64) / (total as f64)
    } else {
        0.0
    };

    let summary = JudgeRunSummary {
        total_evaluated: total,
        passed_count,
        failed_count: total.saturating_sub(passed_count),
        pass_rate,
        avg_latency_ms: avg_latency,
        ledger_head_hash: ledger.head_hash(),
    };

    Ok((ledger, summary))
}

fn evaluate_builtin(trace: &ProductionTrace) -> bool {
    if let Some(output) = &trace.output {
        if let Some(obj) = output.as_object() {
            if obj.contains_key("error")
                && !obj
                    .get("error")
                    .unwrap_or(&serde_json::Value::Null)
                    .is_null()
            {
                return false;
            }
            if let Some(status) = obj.get("status") {
                if status == "error" || status == "fail" {
                    return false;
                }
            }
        }
        true
    } else {
        false
    }
}

fn run_subprocess_pool(
    traces: &[ProductionTrace],
    cmd_str: &str,
    concurrency: usize,
    max_retries: usize,
) -> Result<Vec<JudgeVerdict>, JudgeError> {
    let workers = concurrency.clamp(1, 16);
    let traces_queue = Arc::new(Mutex::new(traces.to_vec()));
    let (tx, rx) = mpsc::channel();

    let mut handles = Vec::new();
    for _ in 0..workers {
        let queue = Arc::clone(&traces_queue);
        let sender = tx.clone();
        let cmd = cmd_str.to_string();

        let handle = thread::spawn(move || loop {
            let item = {
                let Ok(mut guard) = queue.lock() else {
                    break;
                };
                guard.pop()
            };

            let Some(trace) = item else {
                break;
            };

            let start = Instant::now();
            let mut result = None;

            for _ in 0..=max_retries {
                if let Ok(mut child) = Command::new("cmd")
                    .args(["/c", &cmd])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = serde_json::to_writer(&mut stdin, &trace);
                        let _ = stdin.write_all(b"\n");
                    }
                    if let Ok(output) = child.wait_with_output() {
                        if output.status.success() {
                            if let Ok(verdict) =
                                serde_json::from_slice::<JudgeVerdict>(&output.stdout)
                            {
                                result = Some(verdict);
                                break;
                            }
                        }
                    }
                }
            }

            let latency = start.elapsed().as_millis() as u64;
            let final_verdict = result.unwrap_or_else(|| JudgeVerdict {
                trace_id: trace.trace_id.clone(),
                category: trace.category.clone(),
                passed: false,
                score: 0.0,
                confidence: 0.0,
                reasoning: "Subprocess judge failed or timed out".to_string(),
                judge_id: "eddy-subprocess".to_string(),
                latency_ms: latency,
                timestamp: trace.timestamp.clone(),
            });

            let _ = sender.send(final_verdict);
        });
        handles.push(handle);
    }
    drop(tx);

    for h in handles {
        let _ = h.join();
    }

    let mut results = Vec::new();
    while let Ok(v) = rx.recv() {
        results.push(v);
    }

    // Preserve order matching traces
    let mut map: HashMap<String, JudgeVerdict> = results
        .into_iter()
        .map(|v| (v.trace_id.clone(), v))
        .collect();
    let mut ordered = Vec::new();
    for t in traces {
        if let Some(v) = map.remove(&t.trace_id) {
            ordered.push(v);
        }
    }
    Ok(ordered)
}
