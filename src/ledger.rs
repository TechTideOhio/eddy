use crate::ingest::JudgeVerdict;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use thiserror::Error;

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("failed to read file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse ledger line {line}: {source}")]
    JsonParse {
        line: usize,
        source: serde_json::Error,
    },
    #[error("ledger verification failed at sequence {sequence}: {message}")]
    Tamper { sequence: u64, message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub sequence: u64,
    pub prev_hash: String,
    pub entry_hash: String,
    pub verdict: JudgeVerdict,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerdictLedger {
    pub entries: Vec<LedgerEntry>,
}

pub fn compute_entry_hash(prev_hash: &str, sequence: u64, verdict: &JudgeVerdict) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"eddy-verdict-v1\n");
    hasher.update(prev_hash.as_bytes());
    hasher.update(b":");
    hasher.update(sequence.to_le_bytes());
    hasher.update(b":");
    let canonical = serde_json::to_string(verdict).unwrap_or_default();
    hasher.update(canonical.as_bytes());
    format!("{:x}", hasher.finalize())
}

impl VerdictLedger {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn append(&mut self, verdict: JudgeVerdict) -> &LedgerEntry {
        let sequence = self.entries.len() as u64;
        let prev_hash = if let Some(last) = self.entries.last() {
            last.entry_hash.clone()
        } else {
            GENESIS_HASH.to_string()
        };
        let entry_hash = compute_entry_hash(&prev_hash, sequence, &verdict);
        let entry = LedgerEntry {
            sequence,
            prev_hash,
            entry_hash,
            verdict,
        };
        self.entries.push(entry);
        &self.entries[self.entries.len() - 1]
    }

    pub fn verify(&self) -> Result<(), LedgerError> {
        let mut expected_prev = GENESIS_HASH.to_string();
        for entry in &self.entries {
            if entry.prev_hash != expected_prev {
                return Err(LedgerError::Tamper {
                    sequence: entry.sequence,
                    message: format!(
                        "prev_hash mismatch: expected {}, got {}",
                        expected_prev, entry.prev_hash
                    ),
                });
            }
            let computed = compute_entry_hash(&entry.prev_hash, entry.sequence, &entry.verdict);
            if entry.entry_hash != computed {
                return Err(LedgerError::Tamper {
                    sequence: entry.sequence,
                    message: format!(
                        "entry_hash mismatch: expected {}, got {}",
                        computed, entry.entry_hash
                    ),
                });
            }
            expected_prev = entry.entry_hash.clone();
        }
        Ok(())
    }

    pub fn head_hash(&self) -> String {
        self.entries
            .last()
            .map(|e| e.entry_hash.clone())
            .unwrap_or_else(|| GENESIS_HASH.to_string())
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), LedgerError> {
        let p = path.as_ref();
        let mut file = File::create(p).map_err(|e| LedgerError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        for entry in &self.entries {
            let json = serde_json::to_string(entry).map_err(|e| LedgerError::JsonParse {
                line: entry.sequence as usize,
                source: e,
            })?;
            writeln!(file, "{json}").map_err(|e| LedgerError::Io {
                path: p.display().to_string(),
                source: e,
            })?;
        }
        Ok(())
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, LedgerError> {
        let p = path.as_ref();
        let file = File::open(p).map_err(|e| LedgerError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        let reader = BufReader::new(file);
        let mut entries = Vec::new();

        for (idx, line_res) in reader.lines().enumerate() {
            let line = line_res.map_err(|e| LedgerError::Io {
                path: p.display().to_string(),
                source: e,
            })?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let entry: LedgerEntry =
                serde_json::from_str(trimmed).map_err(|e| LedgerError::JsonParse {
                    line: idx + 1,
                    source: e,
                })?;
            entries.push(entry);
        }

        let ledger = Self { entries };
        ledger.verify()?;
        Ok(ledger)
    }
}
