use bessopt_core::squared_ranges;
use std::{hint::black_box, time::Instant};
fn main() {
    let n = 1 << 20;
    let tri = |i: usize, p: usize| (i % p).min(p - i % p);
    let x: Vec<_> = (0..=n)
        .map(|i| (tri(i, 4096) + 2 * tri(i, 238) + 4 * tri(i, 30) + 8 * tri(i, 6)) as f64 / 4096.)
        .collect();
    let mut scratch = vec![0.; x.len()];
    for run in 0..12 {
        let start = Instant::now();
        let sum = squared_ranges(black_box(&x), &mut scratch);
        black_box(sum);
        let ns = start.elapsed().as_nanos();
        if run >= 3 {
            println!("{ns} {sum:.17}")
        }
    }
}
