use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("failed to read file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse JSONL on line {line}: {source}")]
    JsonParse {
        line: usize,
        source: serde_json::Error,
    },
    #[error("validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductionTrace {
    pub trace_id: String,
    pub timestamp: String,
    pub category: String,
    pub input: serde_json::Value,
    #[serde(default)]
    pub output: Option<serde_json::Value>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JudgeVerdict {
    pub trace_id: String,
    pub category: String,
    pub passed: bool,
    pub score: f64,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default = "default_judge_id")]
    pub judge_id: String,
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub timestamp: String,
}

fn default_confidence() -> f64 {
    1.0
}

fn default_judge_id() -> String {
    "eddy-default-judge".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowVerdict {
    pub trace_id: String,
    pub candidate_id: String,
    pub category: String,
    pub passed: bool,
    pub score: f64,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default)]
    pub user_visible: bool,
    #[serde(default)]
    pub timestamp: String,
}

pub fn load_traces(path: impl AsRef<Path>) -> Result<Vec<ProductionTrace>, IngestError> {
    let p = path.as_ref();
    let file = File::open(p).map_err(|e| IngestError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    let reader = BufReader::new(file);
    let mut traces = Vec::new();

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let trace: ProductionTrace =
            serde_json::from_str(trimmed).map_err(|e| IngestError::JsonParse {
                line: idx + 1,
                source: e,
            })?;
        traces.push(trace);
    }
    Ok(traces)
}

pub fn load_verdicts(path: impl AsRef<Path>) -> Result<Vec<JudgeVerdict>, IngestError> {
    let p = path.as_ref();
    let file = File::open(p).map_err(|e| IngestError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    let reader = BufReader::new(file);
    let mut verdicts = Vec::new();

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let verdict: JudgeVerdict =
            serde_json::from_str(trimmed).map_err(|e| IngestError::JsonParse {
                line: idx + 1,
                source: e,
            })?;
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

pub fn load_shadow_verdicts(path: impl AsRef<Path>) -> Result<Vec<ShadowVerdict>, IngestError> {
    let p = path.as_ref();
    let file = File::open(p).map_err(|e| IngestError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    let reader = BufReader::new(file);
    let mut verdicts = Vec::new();

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let verdict: ShadowVerdict =
            serde_json::from_str(trimmed).map_err(|e| IngestError::JsonParse {
                line: idx + 1,
                source: e,
            })?;
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

pub fn write_traces(
    path: impl AsRef<Path>,
    traces: &[ProductionTrace],
) -> Result<(), IngestError> {
    let p = path.as_ref();
    let mut file = File::create(p).map_err(|e| IngestError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    for t in traces {
        let json = serde_json::to_string(t).map_err(|e| IngestError::Validation(e.to_string()))?;
        writeln!(file, "{json}").map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
    }
    Ok(())
}

pub fn write_verdicts(
    path: impl AsRef<Path>,
    verdicts: &[JudgeVerdict],
) -> Result<(), IngestError> {
    let p = path.as_ref();
    let mut file = File::create(p).map_err(|e| IngestError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    for v in verdicts {
        let json = serde_json::to_string(v).map_err(|e| IngestError::Validation(e.to_string()))?;
        writeln!(file, "{json}").map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
    }
    Ok(())
}
