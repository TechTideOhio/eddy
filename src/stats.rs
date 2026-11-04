use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McNemarResult {
    pub b_regressions: usize,
    pub c_improvements: usize,
    pub a_concordant_pass: usize,
    pub d_concordant_fail: usize,
    pub discordant_total: usize,
    pub chi_squared: f64,
    pub p_value: f64,
    pub significant: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WilsonInterval {
    pub lower: f64,
    pub point: f64,
    pub upper: f64,
}

pub fn wilson_score_interval(successes: usize, total: usize, z: f64) -> WilsonInterval {
    if total == 0 {
        return WilsonInterval {
            lower: 0.0,
            point: 0.0,
            upper: 0.0,
        };
    }

    let n = total as f64;
    let p = (successes as f64) / n;
    let z2 = z * z;

    let center = (p + z2 / (2.0 * n)) / (1.0 + z2 / n);
    let term1 = (p * (1.0 - p)) / n;
    let term2 = z2 / (4.0 * n * n);
    let margin = (z / (1.0 + z2 / n)) * (term1 + term2).sqrt();

    WilsonInterval {
        lower: (center - margin).max(0.0),
        point: p,
        upper: (center + margin).min(1.0),
    }
}

pub fn exact_mcnemar_test(
    b_regressions: usize,
    c_improvements: usize,
    a_concordant_pass: usize,
    d_concordant_fail: usize,
    alpha: f64,
) -> McNemarResult {
    let n_disc = b_regressions + c_improvements;

    if n_disc == 0 {
        return McNemarResult {
            b_regressions,
            c_improvements,
            a_concordant_pass,
            d_concordant_fail,
            discordant_total: 0,
            chi_squared: 0.0,
            p_value: 1.0,
            significant: false,
        };
    }

    // Edwards continuity-corrected Chi-squared
    let diff = (b_regressions as f64 - c_improvements as f64).abs();
    let chi_squared = if diff > 1.0 {
        (diff - 1.0).powi(2) / (n_disc as f64)
    } else {
        0.0
    };

    // Exact two-sided binomial test under p = 0.5
    let k = b_regressions.min(c_improvements);
    let mut cumulative_prob = 0.0;
    for i in 0..=k {
        cumulative_prob += binomial_pmf(n_disc, i, 0.5);
    }

    let mut p_val = cumulative_prob * 2.0;
    if k * 2 == n_disc {
        p_val = 1.0;
    }
    p_val = p_val.min(1.0);

    let significant = p_val < alpha;

    McNemarResult {
        b_regressions,
        c_improvements,
        a_concordant_pass,
        d_concordant_fail,
        discordant_total: n_disc,
        chi_squared,
        p_value: p_val,
        significant,
    }
}

pub fn binomial_pmf(n: usize, k: usize, p: f64) -> f64 {
    if k > n {
        return 0.0;
    }
    if p <= 0.0 {
        return if k == 0 { 1.0 } else { 0.0 };
    }
    if p >= 1.0 {
        return if k == n { 1.0 } else { 0.0 };
    }

    let log_comb = log_combinations(n, k);
    let log_prob = log_comb + (k as f64) * p.ln() + ((n - k) as f64) * (1.0 - p).ln();
    log_prob.exp()
}

fn log_combinations(n: usize, k: usize) -> f64 {
    if k == 0 || k == n {
        return 0.0;
    }
    log_factorial(n) - log_factorial(k) - log_factorial(n - k)
}

fn log_factorial(n: usize) -> f64 {
    let mut sum = 0.0;
    for i in 2..=n {
        sum += (i as f64).ln();
    }
    sum
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CusumDetector {
    pub baseline_fail_rate: f64,
    pub slack_k: f64,
    pub threshold_warn: f64,
    pub threshold_page: f64,
    pub current_s: f64,
}

impl CusumDetector {
    pub fn new(
        baseline_fail_rate: f64,
        slack_k: f64,
        threshold_warn: f64,
        threshold_page: f64,
    ) -> Self {
        Self {
            baseline_fail_rate,
            slack_k,
            threshold_warn,
            threshold_page,
            current_s: 0.0,
        }
    }

    pub fn update(&mut self, observed_fail_indicator: f64) -> f64 {
        // Tabular CUSUM update for detecting upward shift in failure rate
        let deviation = observed_fail_indicator - self.baseline_fail_rate - self.slack_k;
        self.current_s = (self.current_s + deviation).max(0.0);
        self.current_s
    }

    pub fn is_warning(&self) -> bool {
        self.current_s >= self.threshold_warn
    }

    pub fn is_page(&self) -> bool {
        self.current_s >= self.threshold_page
    }
}

/// Rogan-Gladen (1978) prevalence estimator for misclassified binary test data.
/// Corrects observed failure rate using judge Sensitivity (TPR) and Specificity (TNR).
pub fn rogan_gladen_estimator(observed_prevalence: f64, tpr: f64, tnr: f64) -> Option<f64> {
    let denom = tpr + tnr - 1.0;
    if denom.abs() < 1e-6 {
        return None;
    }
    let corrected = (observed_prevalence - (1.0 - tnr)) / denom;
    Some(corrected.clamp(0.0, 1.0))
}
