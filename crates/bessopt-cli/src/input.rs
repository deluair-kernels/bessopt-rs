use bessopt_core::Market;
use std::fs;
pub fn rows(path: &str, n: usize) -> Result<Vec<Vec<f64>>, String> {
    if path.ends_with(".json") {
        let rows: Vec<Vec<f64>> =
            serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("{path} {e}"))?;
        if rows
            .iter()
            .any(|r| r.len() != n || !r.iter().all(|v| v.is_finite()))
        {
            return Err(format!("{path} expected rows of {n} finite numbers"));
        }
        return Ok(rows);
    }
    fs::read_to_string(path)
        .map_err(|e| format!("{path} {e}"))?
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim().starts_with('#'))
        .map(|(i, l)| {
            let r: Vec<_> = l
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect();
            if r.len() != n || l.split(',').count() != n {
                return Err(format!("{path} line {} expected {n} finite numbers", i + 1));
            }
            Ok(r)
        })
        .collect()
}
pub fn markets(path: &str) -> Result<Vec<Market>, String> {
    rows(path, 23)?
        .iter()
        .map(|r| {
            let pair = |i: usize| [r[i], r[i + 1]];
            let four = |i: usize| [r[i], r[i + 1], r[i + 2], r[i + 3]];
            Ok(Market {
                da: r[0],
                rt: r[1],
                fixed_da: match r[2] {
                    0. => None,
                    1. => Some(r[3]),
                    _ => return Err("lock must be 0/1".into()),
                },
                capacity: four(4),
                limit: four(8),
                sustain: four(12),
                mileage_price: pair(16),
                mileage: pair(18),
                duty: pair(20),
                ambient_k: r[22],
            })
        })
        .collect()
}
