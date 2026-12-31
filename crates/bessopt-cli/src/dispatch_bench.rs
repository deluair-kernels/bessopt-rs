//! Lossless LP specialization shared with the independent SciPy formulation.
use bessopt_core::{Aging, Plant};
use std::{hint::black_box, time::Instant};
mod input;
fn main() {
    let plant = Plant {
        mwh: 2.,
        mw: 1.,
        hours: 1.,
        initial_soc: 0.5,
        initial_k: 298.15,
        terminal_soc: Some(0.5),
        curve: vec![[0.5, 1., 1.]],
        replacement_cost: 0.,
        aging: Aging {
            full_cycle: 0.,
            exponent: 2.,
            segments: 8,
            rate_factor: 0.,
            soc_factor: 0.,
            annual: 0.,
            activation_j_mol: 0.,
            thermal_k_per_mw: 0.,
            tau_hours: 1.,
        },
    };
    let market = input::markets(&std::env::args().nth(1).expect("market path")).unwrap();
    for run in 0..12 {
        let start = Instant::now();
        let report = plant.solve(black_box(&market)).unwrap();
        let ns = start.elapsed().as_nanos();
        if run >= 3 {
            println!("{ns} {:.17}", report.revenue)
        }
    }
}
