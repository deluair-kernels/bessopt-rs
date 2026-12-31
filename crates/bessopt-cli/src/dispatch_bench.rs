//! Lossless LP specialization shared with the independent SciPy formulation.
use bessopt_core::{Aging, Market, Plant};
use std::{hint::black_box, time::Instant};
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
    let market: Vec<_> = (0..24)
        .map(|t| Market {
            da: ((t * 29) % 97 - 15) as f64,
            rt: ((t * 13) % 79 - 12) as f64,
            fixed_da: None,
            capacity: [3, 7, 11, 13].map(|j| ((t * j) % 17) as f64),
            limit: [0.4, 0.5, 0.6, 0.7],
            sustain: [0.25, 0.5, 0.75, 0.5],
            mileage_price: [2., 1.],
            mileage: [3., 2.],
            duty: [0.2, 0.1],
            ambient_k: 298.15,
        })
        .collect();
    for run in 0..12 {
        let start = Instant::now();
        let report = plant.solve(black_box(&market)).unwrap();
        let ns = start.elapsed().as_nanos();
        if run >= 3 {
            println!("{ns} {:.17}", report.revenue)
        }
    }
}
