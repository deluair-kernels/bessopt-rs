use bessopt_core::{augment, Aging, Plant};
use std::{env, process::ExitCode};
mod input;
use input::{markets, rows};
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [mode, file, arg] = args.as_slice() {
        if mode == "forecast" || mode == "screen" {
            let grid = bessopt_core::grid::Grid::read(file)?;
            eprintln!("hours={} reconstructed={}", grid.net.len(), grid.repaired);
            if mode == "forecast" {
                let fit = grid.forecast(arg.parse().map_err(|_| "invalid split")?)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&fit).map_err(|e| e.to_string())?
                );
            } else {
                let req = grid.daily_requests(arg.parse().map_err(|_| "invalid MW")?, 0.95)?;
                let mut screen = bessopt_core::grid::Screen::default();
                let d: [f64; 24] = std::array::from_fn(|i| 1. + i as f64 / 2.);
                let mut out = [0.; 24];
                screen.damage(&req, &d, &mut out)?;
                println!("hours,squared_depth");
                for (h, v) in d.into_iter().zip(out) {
                    println!("{h},{v}")
                }
            }
            return Ok(());
        }
    }
    if args
        .first()
        .is_some_and(|s| s == "augment" || s == "vintages")
        && args.len() == 5
    {
        let num = |i: usize| {
            args[i]
                .parse::<f64>()
                .map_err(|_| "invalid capacity".to_string())
        };
        let losses: Vec<_> = rows(&args[4], 1)?.iter().map(|r| r[0]).collect();
        println!("year,before_mwh,added_mwh,installed_mwh,soh");
        let sizing = if args[0] == "vintages" {
            bessopt_core::augment_vintages
        } else {
            augment
        };
        for (i, y) in sizing(num(1)?, num(2)?, num(3)?, &losses)?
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
            "usage: bessopt PLANT CURVE MARKET [VINTAGE_DIR or SIGNAL.json] | augment or vintages INITIAL TARGET BLOCK LOSSES | screen GRID MW | forecast GRID SPLIT"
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
        if dir.ends_with(".json") {
            let data: Vec<Vec<[f64; 2]>> =
                serde_json::from_slice(&std::fs::read(dir).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            let pulses: Vec<Vec<_>> = data
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|[fraction, signal]| bessopt_core::Pulse { fraction, signal })
                        .collect()
                })
                .collect();
            plant.solve_signal(&actual, &pulses)?
        } else {
            let forecasts = (0..actual.len())
                .map(|i| markets(&format!("{dir}/{i}.csv")))
                .collect::<Result<Vec<_>, _>>()?;
            plant.mpc(&actual, &forecasts)?
        }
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
    eprintln!(
        "throughput_mwh={} peak_kelvin={} rainflow_cuts={} capacity={} mileage={} activation={}",
        report.throughput_mwh,
        report.peak_kelvin,
        report.rainflow_cuts,
        report.capacity_revenue,
        report.mileage_revenue,
        report.activation_revenue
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
