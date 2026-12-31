//! Fixed-hour grid series and storage duration screening.
use chrono::{NaiveDateTime, TimeDelta, Timelike};
use serde::{Deserialize, Deserializer};
use std::{fs, path::Path};

fn number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Field {
        Value(f64),
        Text(String),
    }
    let x = match Option::<Field>::deserialize(d)? {
        None => return Ok(None),
        Some(Field::Value(x)) => x,
        Some(Field::Text(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "" | "na" | "nan" | "null" | "n/a" => return Ok(None),
            v => v.parse().map_err(serde::de::Error::custom)?,
        },
    };
    if x.is_nan() {
        return Ok(None);
    }
    if !x.is_finite() {
        return Err(serde::de::Error::custom("nonfinite measurement"));
    }
    Ok(Some(x))
}
#[derive(Deserialize)]
struct Row {
    hour_idx: usize,
    lst_timestamp: String,
    #[serde(default, deserialize_with = "number")]
    demand_mw: Option<f64>,
    #[serde(default, deserialize_with = "number")]
    wind_mw: Option<f64>,
    #[serde(default, deserialize_with = "number")]
    solar_mw: Option<f64>,
    #[serde(default, deserialize_with = "number")]
    vre_mw: Option<f64>,
}

#[derive(Default, Debug)]
pub struct Grid {
    pub timestamps: Vec<String>,
    pub net: Vec<f64>,
    pub wind: Vec<f64>,
    pub solar: Vec<f64>,
    pub repaired: usize,
}
impl Grid {
    /// Reconstruct one missing renewable field by identity. Never drop hours.
    pub fn read(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let rows: Vec<Row> = if path.extension().is_some_and(|s| s == "json") {
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
        } else {
            csv::ReaderBuilder::new()
                .trim(csv::Trim::All)
                .from_reader(&bytes[..])
                .deserialize()
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        };
        if rows.is_empty() {
            return Err("empty grid".into());
        }
        let mut g = Grid::default();
        let first = rows[0].hour_idx;
        let mut previous = None;
        for (i, r) in rows.into_iter().enumerate() {
            let stamp = NaiveDateTime::parse_from_str(&r.lst_timestamp, "%Y-%m-%d %H:%M")
                .map_err(|e| format!("timestamp row {i}: {e}"))?;
            if r.hour_idx.checked_sub(first) != Some(i)
                || stamp.minute() != 0
                || previous.is_some_and(|p| stamp.signed_duration_since(p) != TimeDelta::hours(1))
            {
                return Err(format!("out of order or missing hour at row {i}"));
            }
            previous = Some(stamp);
            let demand = r
                .demand_mw
                .ok_or_else(|| format!("missing demand at row {i}"))?;
            let (w, s, v) = match (r.wind_mw, r.solar_mw, r.vre_mw) {
                (Some(w), Some(s), Some(v)) => (w, s, v),
                (Some(w), Some(s), None) => {
                    g.repaired += 1;
                    (w, s, w + s)
                }
                (Some(w), None, Some(v)) => {
                    g.repaired += 1;
                    (w, v - w, v)
                }
                (None, Some(s), Some(v)) => {
                    g.repaired += 1;
                    (v - s, s, v)
                }
                _ => return Err(format!("missing renewables at row {i}")),
            };
            if !(w + s).is_finite() || (w + s - v).abs() > 1e-6 || !(demand - v).is_finite() {
                return Err(format!("invalid renewable total or net demand at row {i}"));
            }
            g.timestamps.push(r.lst_timestamp);
            g.net.push(demand - v);
            g.wind.push(w);
            g.solar.push(s);
        }
        Ok(g)
    }
    /// DC energy requests in rated-power hours, positive for charging.
    pub fn daily_requests(&self, mw: f64, eta: f64) -> Result<Vec<f64>, String> {
        if !self.net.len().is_multiple_of(24)
            || self.net.is_empty()
            || !crate::positive(mw)
            || !crate::positive(eta)
            || eta > 1.
        {
            return Err("expected whole days, positive MW and efficiency in (0,1]".into());
        }
        let mut out = Vec::with_capacity(self.net.len());
        for day in self.net.as_chunks::<24>().0 {
            let mean = day.iter().sum::<f64>() / 24.;
            for &x in day {
                let p = ((mean - x) / mw).clamp(-1., 1.);
                let dc = if p > 0. { p * eta } else { p / eta };
                if !dc.is_finite() {
                    return Err("nonfinite request".into());
                }
                out.push(dc);
            }
        }
        Ok(out)
    }
}

/// For a monotone run, saturation at every hour gives the same final state
/// as saturation once after summing. Only those endpoints enter rainflow.
#[derive(Default)]
pub struct Screen {
    runs: Vec<f64>,
    scratch: Vec<f64>,
}
impl Screen {
    /// Return weighted squared SoC depth per duration, starting half full.
    pub fn damage(
        &mut self,
        requests: &[f64],
        durations: &[f64],
        out: &mut [f64],
    ) -> Result<(), String> {
        if durations.len() != out.len()
            || !durations
                .iter()
                .all(|&x| crate::positive(x) && x.recip().is_finite())
        {
            return Err("invalid durations or output shape".into());
        }
        self.runs.clear();
        let mut run = 0.;
        for &x in requests {
            if !x.is_finite() {
                return Err("invalid DC request".into());
            }
            if x == 0. {
                continue;
            }
            if (x > 0.) != (run > 0.) && run != 0. {
                self.runs.push(run);
                run = 0.;
            }
            run += x;
        }
        self.runs.push(run);
        self.scratch.resize(self.runs.len() + 1, 0.);
        for (&duration, result) in durations.iter().zip(out) {
            *result = crate::rain::saturated_damage(&self.runs, duration, &mut self.scratch);
        }
        Ok(())
    }
}
