use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SpecError {
    #[error("failed to read specification file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse TOML specification: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteHeader {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SamplingConfig {
    #[serde(default = "default_sample_rate_bp")]
    pub default_rate_bp: u32,
    #[serde(default = "default_salt")]
    pub salt: String,
    #[serde(default)]
    pub category_rates_bp: BTreeMap<String, u32>,
}

fn default_sample_rate_bp() -> u32 {
    1000 // 10.00%
}

fn default_salt() -> String {
    "eddy-traffic-sample-v1".to_string()
}

impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            default_rate_bp: default_sample_rate_bp(),
            salt: default_salt(),
            category_rates_bp: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftConfig {
    #[serde(default = "default_window_size")]
    pub window_size: usize,
    #[serde(default = "default_cusum_k")]
    pub cusum_k: f64,
    #[serde(default = "default_cusum_h_warn")]
    pub cusum_h_warn: f64,
    #[serde(default = "default_cusum_h_page")]
    pub cusum_h_page: f64,
    #[serde(default = "default_wilson_z")]
    pub wilson_z: f64,
    #[serde(default = "default_max_drop")]
    pub max_drop: f64,
}

fn default_window_size() -> usize {
    50
}

fn default_cusum_k() -> f64 {
    0.02
}

fn default_cusum_h_warn() -> f64 {
    1.5
}

fn default_cusum_h_page() -> f64 {
    3.0
}

fn default_wilson_z() -> f64 {
    1.96 // 95% confidence
}

fn default_max_drop() -> f64 {
    0.05
}

impl Default for DriftConfig {
    fn default() -> Self {
        Self {
            window_size: default_window_size(),
            cusum_k: default_cusum_k(),
            cusum_h_warn: default_cusum_h_warn(),
            cusum_h_page: default_cusum_h_page(),
            wilson_z: default_wilson_z(),
            max_drop: default_max_drop(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowConfig {
    #[serde(default = "default_candidate_id")]
    pub candidate_id: String,
    pub model_tag: Option<String>,
    pub prompt_tag: Option<String>,
    #[serde(default = "default_mcnemar_alpha")]
    pub mcnemar_alpha: f64,
    #[serde(default = "default_max_regression_delta")]
    pub max_regression_delta: f64,
    #[serde(default = "default_enforce_user_isolated")]
    pub enforce_user_isolated: bool,
}

fn default_candidate_id() -> String {
    "candidate-shadow".to_string()
}

fn default_mcnemar_alpha() -> f64 {
    0.05
}

fn default_max_regression_delta() -> f64 {
    0.02
}

fn default_enforce_user_isolated() -> bool {
    true
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            candidate_id: default_candidate_id(),
            model_tag: None,
            prompt_tag: None,
            mcnemar_alpha: default_mcnemar_alpha(),
            max_regression_delta: default_max_regression_delta(),
            enforce_user_isolated: default_enforce_user_isolated(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CategorySpec {
    pub baseline_pass_rate: f64,
    pub floor_pass_rate: Option<f64>,
    pub max_drop: Option<f64>,
    pub sample_rate_bp: Option<u32>,
    pub judge_tpr: Option<f64>,
    pub judge_tnr: Option<f64>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomicsConfig {
    #[serde(default = "default_daily_traffic")]
    pub daily_traffic_traces: usize,
    #[serde(default = "default_judge_cost")]
    pub judge_cost_per_eval_usd: f64,
    #[serde(default = "default_shadow_cost")]
    pub shadow_replay_cost_usd: f64,
    #[serde(default = "default_prevented_cost")]
    pub prevented_incident_cost_usd: f64,
}

fn default_daily_traffic() -> usize {
    100_000
}

fn default_judge_cost() -> f64 {
    0.004
}

fn default_shadow_cost() -> f64 {
    0.008
}

fn default_prevented_cost() -> f64 {
    15_000.0
}

impl Default for EconomicsConfig {
    fn default() -> Self {
        Self {
            daily_traffic_traces: default_daily_traffic(),
            judge_cost_per_eval_usd: default_judge_cost(),
            shadow_replay_cost_usd: default_shadow_cost(),
            prevented_incident_cost_usd: default_prevented_cost(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EddySpec {
    pub suite: SuiteHeader,
    #[serde(default)]
    pub sampling: SamplingConfig,
    #[serde(default)]
    pub drift: DriftConfig,
    #[serde(default)]
    pub shadow: ShadowConfig,
    #[serde(default)]
    pub category: BTreeMap<String, CategorySpec>,
    #[serde(default)]
    pub economics: EconomicsConfig,
}

impl EddySpec {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, SpecError> {
        let p = path.as_ref();
        let text = fs::read_to_string(p).map_err(|e| SpecError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        Self::from_toml(&text)
    }

    pub fn from_toml(content: &str) -> Result<Self, SpecError> {
        let spec: Self = toml::from_str(content)?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), SpecError> {
        if self.suite.name.trim().is_empty() {
            return Err(SpecError::Validation(
                "suite.name cannot be empty".to_string(),
            ));
        }
        if self.sampling.default_rate_bp > 10000 {
            return Err(SpecError::Validation(
                "sampling.default_rate_bp cannot exceed 10000 basis points".to_string(),
            ));
        }
        for (cat, rate) in &self.sampling.category_rates_bp {
            if *rate > 10000 {
                return Err(SpecError::Validation(format!(
                    "sampling rate for category '{cat}' cannot exceed 10000 basis points"
                )));
            }
        }
        for (cat, cfg) in &self.category {
            if !(0.0..=1.0).contains(&cfg.baseline_pass_rate) {
                return Err(SpecError::Validation(format!(
                    "category '{cat}' baseline_pass_rate must be between 0.0 and 1.0"
                )));
            }
            if let Some(floor) = cfg.floor_pass_rate {
                if !(0.0..=1.0).contains(&floor) {
                    return Err(SpecError::Validation(format!(
                        "category '{cat}' floor_pass_rate must be between 0.0 and 1.0"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn get_sample_rate_bp(&self, category: &str) -> u32 {
        if let Some(cfg) = self.category.get(category) {
            if let Some(rate) = cfg.sample_rate_bp {
                return rate;
            }
        }
        if let Some(rate) = self.sampling.category_rates_bp.get(category) {
            return *rate;
        }
        self.sampling.default_rate_bp
    }
}
