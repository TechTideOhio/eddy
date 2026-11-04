use crate::spec::EddySpec;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlineEvalEconomics {
    pub daily_traffic_traces: usize,
    pub daily_sampled_traces: usize,
    pub sampling_rate_percent: f64,
    pub unscaled_daily_eval_cost_usd: f64,
    pub actual_daily_eval_cost_usd: f64,
    pub annual_sampling_savings_usd: f64,
    pub savings_percentage: f64,
    pub shadow_replay_cost_usd: f64,
    pub prevented_incident_value_usd: f64,
    pub net_economic_value_usd: f64,
    pub roi_multiple: f64,
}

impl OnlineEvalEconomics {
    pub fn calculate(
        spec: &EddySpec,
        sampled_count: usize,
        total_traces: usize,
        regressing_or_drifting_categories: usize,
    ) -> Self {
        let daily_traffic = spec.economics.daily_traffic_traces;
        let rate_pct = if total_traces > 0 {
            (sampled_count as f64) / (total_traces as f64)
        } else {
            (spec.sampling.default_rate_bp as f64) / 10000.0
        };

        let daily_sampled = ((daily_traffic as f64) * rate_pct).round() as usize;

        let unscaled_daily = (daily_traffic as f64) * spec.economics.judge_cost_per_eval_usd;
        let actual_daily = (daily_sampled as f64) * spec.economics.judge_cost_per_eval_usd;

        let daily_savings = unscaled_daily - actual_daily;
        let annual_savings = daily_savings * 365.0;
        let savings_percentage = if unscaled_daily > 0.0 {
            (daily_savings / unscaled_daily) * 100.0
        } else {
            0.0
        };

        let shadow_cost = (sampled_count as f64) * spec.economics.shadow_replay_cost_usd;

        let prevented_value = if regressing_or_drifting_categories > 0 {
            spec.economics.prevented_incident_cost_usd * (regressing_or_drifting_categories as f64)
        } else {
            0.0
        };

        let total_cost = actual_daily + shadow_cost;
        let net_value = prevented_value + annual_savings - total_cost;
        let roi_multiple = if total_cost > 0.0 {
            (prevented_value + annual_savings) / total_cost
        } else {
            0.0
        };

        Self {
            daily_traffic_traces: daily_traffic,
            daily_sampled_traces: daily_sampled,
            sampling_rate_percent: rate_pct * 100.0,
            unscaled_daily_eval_cost_usd: unscaled_daily,
            actual_daily_eval_cost_usd: actual_daily,
            annual_sampling_savings_usd: annual_savings,
            savings_percentage,
            shadow_replay_cost_usd: shadow_cost,
            prevented_incident_value_usd: prevented_value,
            net_economic_value_usd: net_value,
            roi_multiple,
        }
    }
}
