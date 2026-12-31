use bessopt_core::grid::{Grid, Screen};
use std::{hint::black_box, time::Instant};

fn main() {
    let inputs: Vec<_> = std::env::args()
        .skip(1)
        .map(|p| Grid::read(p).unwrap().daily_requests(5000., 0.95).unwrap())
        .collect();
    // Refuse to time different preprocessed inputs across engines.
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).unwrap();
    assert!(inputs
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .eq(bytes));
    let durations: [f64; 24] = std::array::from_fn(|i| 1. + i as f64 * 0.5);
    let mut screen = Screen::default();
    let mut out = vec![[0.; 24]; inputs.len()];
    for run in 0..12 {
        let t = Instant::now();
        for (x, y) in black_box(&inputs).iter().zip(&mut out) {
            screen.damage(x, &durations, y).unwrap();
        }
        black_box(&out);
        let ns = t.elapsed().as_nanos();
        if run >= 3 {
            print!("{ns}");
            for v in out.iter().flatten() {
                print!(" {v:.17}")
            }
            println!();
        }
    }
}
