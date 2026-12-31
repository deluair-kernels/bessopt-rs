//! Multi-market storage scheduling. Power is positive for injection.
mod dispatch;
pub use dispatch::*;
mod rain;
pub use rain::*;

/// Calibrated fractional capacity losses. Temperatures are kelvin.
#[derive(Clone, Copy, Debug)]
pub struct Aging {
    pub full_cycle: f64,
    pub exponent: f64,
    pub segments: usize,
    pub rate_factor: f64,
    pub soc_factor: f64,
    pub annual: f64,
    pub activation_j_mol: f64,
    pub thermal_k_per_mw: f64,
    pub tau_hours: f64,
}
impl Aging {
    pub fn validate(self) -> Result<(), String> {
        if ![
            self.full_cycle,
            self.rate_factor,
            self.soc_factor,
            self.annual,
            self.activation_j_mol,
            self.thermal_k_per_mw,
        ]
        .iter()
        .all(|x| x.is_finite() && *x >= 0.)
            || !(1.0..=10.).contains(&self.exponent)
            || !(1..=65536).contains(&self.segments)
            || !positive(self.tau_hours)
        {
            return Err("invalid aging parameters".into());
        }
        Ok(())
    }
    /// Stress and right derivative with respect to normalized depth.
    pub fn stress(self, d: f64) -> (f64, f64) {
        let n = self.segments as f64;
        let a = ((d * n).floor().min(n - 1.)) / n;
        let lo = a.powf(self.exponent);
        let slope = ((a + 1. / n).powf(self.exponent) - lo) * n;
        (
            self.full_cycle * (lo + (d - a) * slope),
            self.full_cycle * slope,
        )
    }
    pub fn calendar(self, k: f64, soc: f64, h: f64) -> f64 {
        self.annual * h / 8760.
            * ((self.activation_j_mol / 8.314462618) * (1. / 298.15 - 1. / k)
                + self.soc_factor * (soc - 0.5))
                .exp()
    }
    pub fn temperature(self, start: f64, ambient: f64, loss_mw: f64, h: f64) -> f64 {
        let steady = ambient + self.thermal_k_per_mw * loss_mw;
        steady + (start - steady) * (-h / self.tau_hours).exp()
    }
}
fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

#[derive(Debug)]
pub struct Year {
    pub before_add_mwh: f64,
    pub added_mwh: f64,
    pub installed_mwh: f64,
    pub soh: f64,
}
/// End-of-year additions, assuming a common fractional loss on surviving energy.
pub fn augment(initial: f64, target: f64, block: f64, losses: &[f64]) -> Result<Vec<Year>, String> {
    if ![initial, target, block].into_iter().all(positive) {
        return Err("invalid capacity".into());
    }
    let (mut live, mut installed) = (initial, initial);
    losses
        .iter()
        .map(|&loss| {
            if !(0.0..=1.).contains(&loss) {
                return Err("invalid annual fade".into());
            }
            live *= 1. - loss;
            let before_add_mwh = live;
            let added_mwh = (((target - live) / block - 1e-10).ceil().max(0.)) * block;
            live += added_mwh;
            installed += added_mwh;
            if !installed.is_finite() {
                return Err("capacity overflow".into());
            }
            Ok(Year {
                before_add_mwh,
                added_mwh,
                installed_mwh: installed,
                soh: live / installed,
            })
        })
        .collect()
}
