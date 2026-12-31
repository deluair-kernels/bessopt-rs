use bessopt_core::{augment, Aging, Market, Plant};
use std::{env, fs, process::ExitCode};
fn rows(path: &str, n: usize) -> Result<Vec<Vec<f64>>, String> {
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
fn markets(path: &str) -> Result<Vec<Market>, String> {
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
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "augment") && args.len() == 5 {
        let num = |i: usize| {
            args[i]
                .parse::<f64>()
                .map_err(|_| "invalid capacity".to_string())
        };
        let losses: Vec<_> = rows(&args[4], 1)?.iter().map(|r| r[0]).collect();
        println!("year,before_mwh,added_mwh,installed_mwh,soh");
        for (i, y) in augment(num(1)?, num(2)?, num(3)?, &losses)?
            .iter()
            .enumerate()
        {
            println!(
                "{},{},{},{},{}",
                i + 1,
                y.before_add_mwh,
                y.added_mwh,
                y.installed_mwh,
                y.soh
            )
        }
        return Ok(());
    }
    if !(3..=4).contains(&args.len()) {
        return Err(
            "usage: bessopt PLANT CURVE MARKET [VINTAGE_DIR] | augment INITIAL TARGET BLOCK LOSSES"
                .into(),
        );
    }
    let config = rows(&args[0], 16)?;
    if config.len() != 1 {
        return Err("expected one plant row".into());
    }
    let r = &config[0];
    if r[9].fract() != 0. {
        return Err("segments must be integral".into());
    }
    let plant = Plant {
        mwh: r[0],
        mw: r[1],
        hours: r[2],
        initial_soc: r[3],
        initial_k: r[4],
        terminal_soc: (r[5] != -1.).then_some(r[5]),
        replacement_cost: r[6],
        aging: Aging {
            full_cycle: r[7],
            exponent: r[8],
            segments: r[9] as usize,
            rate_factor: r[10],
            soc_factor: r[11],
            annual: r[12],
            activation_j_mol: r[13],
            thermal_k_per_mw: r[14],
            tau_hours: r[15],
        },
        curve: rows(&args[1], 3)?
            .iter()
            .map(|v| [v[0], v[1], v[2]])
            .collect(),
    };
    let actual = markets(&args[2])?;
    let report = if let Some(dir) = args.get(3) {
        let forecasts = (0..actual.len())
            .map(|i| markets(&format!("{dir}/{i}.csv")))
            .collect::<Result<Vec<_>, _>>()?;
        plant.mpc(&actual, &forecasts)?
    } else {
        plant.solve(&actual)?
    };
    println!("da,rt,spin,nonspin,up,down,soc,kelvin,revenue");
    for a in report.awards {
        let [s, n, u, d] = a.ancillary;
        println!(
            "{},{},{s},{n},{u},{d},{},{},{}",
            a.da, a.rt, a.soc, a.kelvin, a.revenue
        )
    }
    eprintln!(
        "revenue={} cycle_fade={} calendar_fade={} net={}",
        report.revenue, report.cycle_fade, report.calendar_fade, report.net
    );
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
