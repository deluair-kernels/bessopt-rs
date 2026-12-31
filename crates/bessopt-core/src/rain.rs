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
            *n = 0;
            break;
        }
        *sum += d * d;
        *n -= 2;
        *top = stack[*n];
    }
    stack[*n] = *top;
    *n += 1;
    *top = v;
}

// Nonzero runs alternate in sign. A run starting at a saturated boundary
// always moves back into the feasible interval.
pub(crate) fn saturated_damage(runs: &[f64], duration: f64, stack: &mut [f64]) -> f64 {
    // Cache the newest pair. On a full cycle the older pair is
    // restored from scratch. On a half cycle neither value spills.
    let mut prev = 0.5;
    // Mirror the trajectory when the first request is negative. Depth
    // is invariant and subsequent pairs are always down then up.
    let scale = runs[0].signum() / duration;
    let mut top = runs[0].mul_add(scale, prev).min(1.);
    let mut n = 0;
    let mut sum = 0.;
    let mut step = |x: f64, up: bool| {
        let v = x.mul_add(scale, top);
        let next = if up { v.min(1.) } else { v.max(0.) };
        loop {
            let d = top - prev;
            let shorter = if up { next < prev } else { next > prev };
            if shorter {
                stack[n] = prev;
                n += 1;
                prev = top;
                break;
            }
            if n == 0 {
                sum += 0.5 * d * d;
                prev = top;
                break;
            }
            sum += d * d;
            n -= 1;
            prev = stack[n];
            if n == 0 {
                break;
            }
            top = prev;
            n -= 1;
            prev = stack[n];
        }
        top = next;
    };
    let (pairs, tail) = runs[1..].as_chunks::<2>();
    for pair in pairs {
        step(pair[0], false);
        step(pair[1], true);
    }
    if let [last] = tail {
        step(*last, false);
    }
    let d = top - prev;
    sum += 0.5 * d * d;
    for &v in stack[..n].iter().rev() {
        let d = prev - v;
        sum += 0.5 * d * d;
        prev = v;
    }
    sum
}

// Keep only unresolved turns. The last point of a monotone excursion is
// provisional, but any ranges already spanned by it stay closed.
pub(crate) fn advance(open: &mut Vec<f64>, v: f64) {
    let n = open.len();
    if open[n - 1] == v {
        return;
    }
    if n >= 2 && (open[n - 1] > open[n - 2]) == (v > open[n - 1]) {
        open.pop();
    }
    while open.len() >= 2 {
        let n = open.len();
        if (open[n - 1] - open[n - 2]).abs() > (v - open[n - 1]).abs() {
            break;
        }
        if n == 2 {
            open[0] = open[1];
            open.pop();
            break;
        }
        open.truncate(n - 2);
    }
    open.push(v);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unresolved_history_preserves_incremental_cost() {
        let mut scratch = [0.; 10];
        let mut cost = |x: &[f64]| squared_ranges(x, &mut scratch);
        for mut code in 0..4096 {
            let mut x = [0.; 8];
            let mut open = vec![0.];
            for v in &mut x[1..7] {
                *v = (code % 4) as f64 / 4.;
                code /= 4;
                advance(&mut open, *v);
            }
            let fixed = cost(&x[..7]) - cost(&open);
            for i in 0..5 {
                x[7] = i as f64 / 4.;
                open.push(x[7]);
                assert_eq!(cost(&x), fixed + cost(&open));
                open.pop();
            }
        }
    }
}
