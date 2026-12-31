//! One-hour-ahead net load diagnostics with a fixed training window.
use crate::grid::Grid;
use nalgebra::{DMatrix, DVector};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Fit {
    pub train_rows: usize,
    pub test_rows: usize,
    pub rank: usize,
    pub coefficients: Vec<f64>,
    pub estimable: Vec<bool>,
    pub max_leverage: f64,
    pub rmse_mw: f64,
    pub persistence_rmse_mw: f64,
    /// Standard errors of the minimum-norm solution, in feature order.
    pub se: std::collections::BTreeMap<String, Vec<f64>>,
}

impl Grid {
    /// Train up to but excluding split. Features and response are in GW.
    /// Retain the redundant VRE series to expose the null space.
    pub fn forecast(&self, split: usize) -> Result<Fit, String> {
        let len = self.net.len();
        if split < 168 + 24 * 3
            || split >= len
            || !split.is_multiple_of(24)
            || self.wind.len() != len
            || self.solar.len() != len
            || self
                .net
                .iter()
                .chain(&self.wind)
                .chain(&self.solar)
                .any(|v| !v.is_finite())
        {
            return Err("expected aligned finite series and a whole-day training boundary".into());
        }
        let n = split - 168;
        let features = |i: usize| {
            let w = self.wind[i - 24] / 1000.;
            let s = self.solar[i - 24] / 1000.;
            [
                1.,
                self.net[i - 1] / 1000.,
                self.net[i - 24] / 1000.,
                self.net[i - 168] / 1000.,
                w,
                s,
                w + s,
            ]
        };
        let x = DMatrix::from_fn(n, 7, |i, j| features(i + 168)[j]);
        let y = DVector::from_iterator(n, self.net[168..split].iter().map(|v| v / 1000.));
        let svd = x
            .clone()
            .try_svd(true, true, 1e-14, 1000)
            .ok_or("SVD failed")?;
        let tol = svd.singular_values.max() * n as f64 * f64::EPSILON;
        let rank = svd.rank(tol);
        let basis = svd.u.as_ref().unwrap().columns(0, rank).into_owned();
        let pinv = svd.pseudo_inverse(tol).map_err(str::to_string)?;
        let beta = &pinv * &y;
        let residual = y - &x * &beta;
        let proj = &pinv * &x;
        let mut fit = Fit {
            train_rows: n,
            test_rows: len - split,
            rank,
            coefficients: beta.as_slice().to_vec(),
            estimable: (0..7).map(|j| (proj[(j, j)] - 1.).abs() < 1e-9).collect(),
            max_leverage: 0.,
            rmse_mw: 0.,
            persistence_rmse_mw: 0.,
            se: Default::default(),
        };
        for i in split..len {
            let pred = features(i)
                .iter()
                .zip(beta.iter())
                .map(|(a, b)| a * b)
                .sum::<f64>();
            fit.rmse_mw += (self.net[i] - 1000. * pred).powi(2);
            fit.persistence_rmse_mw += (self.net[i] - self.net[i - 1]).powi(2);
        }
        fit.rmse_mw = (fit.rmse_mw / fit.test_rows as f64).sqrt();
        fit.persistence_rmse_mw = (fit.persistence_rmse_mw / fit.test_rows as f64).sqrt();
        let scores = DMatrix::from_fn(7, n, |j, i| pinv[(j, i)] * residual[i]);
        let mut hc = [[0.; 7]; 4];
        let mut hac = [0.; 7];
        for i in 0..n {
            let h = x.row(i).transpose().dot(&pinv.column(i));
            if !(0.0..1. - 1e-10).contains(&h) {
                return Err("unstable leverage".into());
            }
            fit.max_leverage = fit.max_leverage.max(h);
            for j in 0..7 {
                let u = scores[(j, i)];
                let v = u * u;
                hc[0][j] += v;
                hc[1][j] += v * n as f64 / (n - rank) as f64;
                hc[2][j] += v / (1. - h);
                hc[3][j] += v / (1. - h).powi(2);
                hac[j] += v;
                for l in 1..=24.min(i) {
                    hac[j] += 2. * (1. - l as f64 / 25.) * u * scores[(j, i - l)];
                }
            }
        }
        let days = n / 24;
        let mut cr = [[0.; 7]; 3];
        let mut influence = Vec::with_capacity(days);
        for g in 0..days {
            // Apply (I - H_gg)^(-1/2) and (I - H_gg)^(-1) in the
            // eigenspace of each day's residual maker.
            let b = pinv.columns(24 * g, 24);
            let r = residual.rows(24 * g, 24);
            // SVD of the thin design basis avoids diagonalizing an
            // almost-identity matrix with many repeated eigenvalues.
            let factors = basis
                .rows(24 * g, 24)
                .into_owned()
                .try_svd(true, false, 1e-14, 1000)
                .ok_or("cluster SVD failed")?;
            let q = factors.u.unwrap();
            let lambda = factors.singular_values.map(|s| 1. - s * s);
            if lambda.min() <= 1e-10 {
                return Err("singular cluster leverage".into());
            }
            let z = q.transpose() * r;
            let adj = b * q;
            let u = b * r;
            let v = &u + &adj * z.component_mul(&lambda.map(|t| t.sqrt().recip() - 1.));
            let w = &u + &adj * z.component_mul(&lambda.map(|t| t.recip() - 1.));
            for j in 0..7 {
                cr[0][j] += u[j] * u[j];
                cr[1][j] += v[j] * v[j];
                cr[2][j] += w[j] * w[j];
            }
            influence.push(u);
        }
        let g = days as f64;
        for j in 0..7 {
            cr[0][j] *= g / (g - 1.) * (n - 1) as f64 / (n - rank) as f64;
            cr[2][j] *= (g - 1.) / g;
        }
        // Fixed-design wild cluster bootstrap. OLS is linear in y, so
        // sign-flipping the day influences is equivalent to refitting.
        let mut state = 0x5eed1234u64;
        let mut mean = [0.; 7];
        let mut boot = [0.; 7];
        for rep in 1..=999 {
            let mut delta = [0.; 7];
            for u in &influence {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let sign = if state >> 63 == 0 { 1. } else { -1. };
                for j in 0..7 {
                    delta[j] += sign * u[j]
                }
            }
            for j in 0..7 {
                let diff = delta[j] - mean[j];
                mean[j] += diff / rep as f64;
                boot[j] += diff * (delta[j] - mean[j]) / 998.;
            }
        }
        for (name, var) in [
            "HC0", "HC1", "HC2", "HC3", "HAC24", "CRV1", "CRV2", "CRV3", "wild999",
        ]
        .into_iter()
        .zip(hc.into_iter().chain([hac]).chain(cr).chain([boot]))
        {
            fit.se.insert(name.into(), var.map(f64::sqrt).to_vec());
        }
        if !fit
            .se
            .values()
            .flatten()
            .chain(&fit.coefficients)
            .all(|x| x.is_finite())
            || !fit.rmse_mw.is_finite()
            || !fit.persistence_rmse_mw.is_finite()
        {
            return Err("forecast overflow".into());
        }
        Ok(fit)
    }
}
