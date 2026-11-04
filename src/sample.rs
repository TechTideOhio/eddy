use crate::ingest::ProductionTrace;
use crate::spec::EddySpec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategorySampleStats {
    pub total: usize,
    pub sampled: usize,
    pub rate_bp: u32,
    pub effective_rate_percent: f64,
    pub ipw_weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SampleSummary {
    pub total_traces: usize,
    pub sampled_traces: usize,
    pub effective_rate_percent: f64,
    pub categories: BTreeMap<String, CategorySampleStats>,
    pub salt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SampledTraceRecord {
    pub trace: ProductionTrace,
    pub hash_bucket: u32,
    pub rate_bp: u32,
    pub ipw_weight: f64,
}

pub fn compute_hash_bucket(salt: &str, trace_id: &str) -> u32 {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(trace_id.as_bytes());
    let hash = hasher.finalize();

    let bytes: [u8; 8] = [
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
    ];
    let val = u64::from_be_bytes(bytes);
    (val % 10000) as u32
}

pub fn is_sampled(salt: &str, trace_id: &str, rate_bp: u32) -> (bool, u32) {
    if rate_bp >= 10000 {
        return (true, 0);
    }
    if rate_bp == 0 {
        return (false, 0);
    }
    let bucket = compute_hash_bucket(salt, trace_id);
    (bucket < rate_bp, bucket)
}

pub fn sample_traces(
    traces: &[ProductionTrace],
    spec: &EddySpec,
) -> (Vec<SampledTraceRecord>, SampleSummary) {
    let mut sampled_records = Vec::new();
    let mut cat_totals: BTreeMap<String, usize> = BTreeMap::new();
    let mut cat_sampled: BTreeMap<String, usize> = BTreeMap::new();

    for t in traces {
        *cat_totals.entry(t.category.clone()).or_insert(0) += 1;
        let rate_bp = spec.get_sample_rate_bp(&t.category);
        let (sampled, bucket) = is_sampled(&spec.sampling.salt, &t.trace_id, rate_bp);

        if sampled {
            *cat_sampled.entry(t.category.clone()).or_insert(0) += 1;
            let ipw_weight = if rate_bp > 0 {
                10000.0 / (rate_bp as f64)
            } else {
                1.0
            };
            sampled_records.push(SampledTraceRecord {
                trace: t.clone(),
                hash_bucket: bucket,
                rate_bp,
                ipw_weight,
            });
        }
    }

    let mut cat_stats = BTreeMap::new();
    for (cat, total) in &cat_totals {
        let sampled = *cat_sampled.get(cat).unwrap_or(&0);
        let rate_bp = spec.get_sample_rate_bp(cat);
        let effective_rate_percent = if *total > 0 {
            (sampled as f64) / (*total as f64) * 100.0
        } else {
            0.0
        };
        let ipw_weight = if rate_bp > 0 {
            10000.0 / (rate_bp as f64)
        } else {
            1.0
        };
        cat_stats.insert(
            cat.clone(),
            CategorySampleStats {
                total: *total,
                sampled,
                rate_bp,
                effective_rate_percent,
                ipw_weight,
            },
        );
    }

    let total_traces = traces.len();
    let sampled_traces = sampled_records.len();
    let effective_rate_percent = if total_traces > 0 {
        (sampled_traces as f64) / (total_traces as f64) * 100.0
    } else {
        0.0
    };

    let summary = SampleSummary {
        total_traces,
        sampled_traces,
        effective_rate_percent,
        categories: cat_stats,
        salt: spec.sampling.salt.clone(),
    };

    (sampled_records, summary)
}
