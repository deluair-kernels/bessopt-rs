use crate::Aging;

/// Indices in the original time series. Residual ranges have weight 0.5.
#[derive(Debug, Clone, Copy)]
pub struct Cycle {
    pub start: usize,
    pub end: usize,
    pub weight: f64,
    pub range: f64,
}
#[derive(Default)]
pub struct Rainflow {
    stack: Vec<usize>,
}
impl Rainflow {
    pub fn with_capacity(n: usize) -> Self {
        Self {
            stack: Vec::with_capacity(n),
        }
    }
    /// ASTM three-point reduction. Caller supplies finite samples.
    pub fn count(&mut self, x: &[f64], mut emit: impl FnMut(Cycle)) {
        let s = &mut self.stack;
        s.clear();
        if x.len() < 2 {
            return;
        }
        s.push(0);
        // Skip plateaus and compare adjacent slopes without multiplying
        // differences (which can underflow for very small excursions).
        let mut i = 1;
        while i < x.len() && x[i] == x[0] {
            i += 1;
        }
        if i == x.len() {
            return;
        }
        let mut rising = x[i] > x[0];
        for j in i + 1..x.len() {
            let a = x[j - 1];
            let b = x[j];
            if a != b && (b > a) != rising {
                push(s, x, j - 1, &mut emit);
                rising = !rising;
            }
        }
        push(s, x, x.len() - 1, &mut emit);
        for pair in s.windows(2) {
            emit(Cycle {
                start: pair[0],
                end: pair[1],
                weight: 0.5,
                range: (x[pair[0]] - x[pair[1]]).abs(),
            })
        }
    }
    /// Capacity loss using cycle endpoint mean SoC and average absolute C-rate
    /// over each counted range. Prefix arrays start at zero.
    pub fn fade(
        &mut self,
        x: &[f64],
        hours: &[f64],
        throughput: &[f64],
        a: Aging,
    ) -> Result<f64, String> {
        if x.len() != hours.len()
            || x.len() != throughput.len()
            || x.iter().any(|v| !(0.0..=1.).contains(v))
            || hours.iter().chain(throughput).any(|v| !v.is_finite())
            || hours.windows(2).any(|p| p[1] <= p[0])
            || throughput.windows(2).any(|p| p[1] < p[0])
        {
            return Err("invalid cycle history".into());
        }
        a.validate()?;
        let mut sum = 0.;
        self.count(
            x,
            |Cycle {
                 start: i,
                 end: j,
                 weight,
                 ..
             }| {
                let rate = (throughput[j] - throughput[i]) / (hours[j] - hours[i]);
                let mean = (x[i] + x[j]) * 0.5;
                sum += weight
                    * a.stress((x[i] - x[j]).abs()).0
                    * (1. + a.rate_factor * rate)
                    * (a.soc_factor * (mean - 0.5)).exp();
            },
        );
        if !sum.is_finite() {
            return Err("cycle stress overflow".into());
        }
        Ok(sum)
    }
}
#[inline]
fn push(s: &mut Vec<usize>, x: &[f64], i: usize, emit: &mut impl FnMut(Cycle)) {
    // Reduce against the incoming reversal before writing it. A closed
    // full cycle then costs no stack writes until the last reduction.
    let xc = x[i];
    let mut n = s.len();
    while n >= 2 {
        let (a, b) = (s[n - 2], s[n - 1]);
        // The counter clears the private stack before each scan. Every
        // retained index was taken from this slice in the current scan.
        let (xa, xb) = (x[a], x[b]);
        let range = (xb - xa).abs();
        if range > (xc - xb).abs() {
            break;
        }
        emit(Cycle {
            start: a,
            end: b,
            range,
            weight: if n == 2 { 0.5 } else { 1. },
        });
        if n == 2 {
            s[0] = b;
            n = 1;
            break;
        }
        n -= 2;
    }
    s.truncate(n);
    s.push(i);
}

/// Quadratic depth damage for scenario sweeps which do not need the cycle
/// endpoints. Reuses caller scratch and keeps the newest reversal in a register.
pub fn squared_ranges(x: &[f64], scratch: &mut [f64]) -> f64 {
    assert!(scratch.len() >= x.len());
    if x.len() < 2 {
        return 0.;
    }
    let mut top = x[0];
    let mut n = 0;
    let mut sum = 0.;
    // Scan independent slopes in blocks to expose instruction parallelism.
    // A plateau needs the previous nonzero slope across the block boundary.
    let mut direction = 0_f64;
    let mut i = 1;
    while i + 8 <= x.len() {
        let block = &x[i - 1..i + 8];
        let mut mask = 0u32;
        let mut flat = false;
        let mut prev = direction;
        for j in 0..8 {
            let d = block[j + 1] - block[j];
            flat |= d == 0.;
            mask |= (((d > 0.) != (prev > 0.)) as u32) << j;
            prev = d;
        }
        if flat || direction == 0. {
            for j in 0..8 {
                let d = block[j + 1] - block[j];
                if d == 0. {
                    continue;
                }
                if direction != 0. && (d > 0.) != (direction > 0.) {
                    reduce(scratch, &mut n, &mut top, block[j], &mut sum)
                }
                direction = d;
            }
        } else {
            while mask != 0 {
                let j = mask.trailing_zeros() as usize;
                reduce(scratch, &mut n, &mut top, block[j], &mut sum);
                mask &= mask - 1;
            }
            direction = prev;
        }
        i += 8;
    }
    for j in i..x.len() {
        let d = x[j] - x[j - 1];
        if d == 0. {
            continue;
        }
        if direction != 0. && (d > 0.) != (direction > 0.) {
            reduce(scratch, &mut n, &mut top, x[j - 1], &mut sum)
        }
        direction = d;
    }
    reduce(scratch, &mut n, &mut top, x[x.len() - 1], &mut sum);
    while n > 0 {
        n -= 1;
        let d = top - scratch[n];
        sum += 0.5 * d * d;
        top = scratch[n];
    }
    sum
}
#[inline(always)]
fn reduce(stack: &mut [f64], n: &mut usize, top: &mut f64, v: f64, sum: &mut f64) {
    while *n > 0 {
        let d = *top - stack[*n - 1];
        if d.abs() > (v - *top).abs() {
            break;
        }
        if *n == 1 {
            *sum += 0.5 * d * d;
            stack[0] = *top;
            *top = v;
            return;
        }
        *sum += d * d;
        *n -= 2;
        *top = stack[*n];
    }
    stack[*n] = *top;
    *n += 1;
    *top = v;
}
