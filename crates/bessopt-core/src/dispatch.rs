use crate::{positive, Aging, Rainflow};
use highs::{Col, HighsModelStatus, RowProblem, Sense};

/// AC C-rate, charge efficiency, discharge efficiency, in ascending order.
/// The last knot must match the nameplate power divided by usable energy.
#[derive(Clone, Debug)]
pub struct Plant {
    pub mwh: f64,
    pub mw: f64,
    pub hours: f64,
    pub initial_soc: f64,
    pub initial_k: f64,
    pub terminal_soc: Option<f64>,
    pub curve: Vec<[f64; 3]>,
    pub aging: Aging,
    pub replacement_cost: f64,
}
/// Ancillary arrays use spin, non-spin, regulation up, regulation down order.
/// Duty is the fraction at full activation in each regulation direction.
#[derive(Clone, Copy, Debug, Default)]
pub struct Market {
    pub da: f64,
    pub rt: f64,
    pub fixed_da: Option<f64>,
    pub capacity: [f64; 4],
    pub limit: [f64; 4],
    pub sustain: [f64; 4],
    pub mileage_price: [f64; 2],
    pub mileage: [f64; 2],
    pub duty: [f64; 2],
    pub ambient_k: f64,
}
/// Fraction of the interval and normalized AGC setpoint (-1 down, +1 up).
#[derive(Clone, Copy, Debug)]
pub struct Pulse {
    pub fraction: f64,
    pub signal: f64,
}
impl Market {
    fn default_pulses(&self) -> [Pulse; 3] {
        let [u, d] = self.duty;
        [
            Pulse {
                fraction: u,
                signal: 1.,
            },
            Pulse {
                fraction: d,
                signal: -1.,
            },
            Pulse {
                fraction: 1. - (u + d),
                signal: 0.,
            },
        ]
    }
}
#[derive(Clone, Debug)]
pub struct Award {
    pub da: f64,
    pub rt: f64,
    pub ancillary: [f64; 4],
    pub soc: f64,
    pub kelvin: f64,
    pub revenue: f64,
}
#[derive(Debug)]
pub struct Report {
    pub awards: Vec<Award>,
    pub cycle_fade: f64,
    pub calendar_fade: f64,
    pub revenue: f64,
    pub net: f64,
    pub throughput_mwh: f64,
    pub peak_kelvin: f64,
    pub rainflow_cuts: usize,
    pub capacity_revenue: f64,
    pub mileage_revenue: f64,
    pub activation_revenue: f64,
}
impl Plant {
    fn validate(&self) -> Result<(), String> {
        self.aging.validate()?;
        if ![self.mwh, self.mw, self.hours, self.initial_k]
            .into_iter()
            .all(positive)
            || !self.replacement_cost.is_finite()
            || self.replacement_cost < 0.
            || !(0.0..=1.).contains(&self.initial_soc)
            || self.terminal_soc.is_some_and(|v| !(0.0..=1.).contains(&v))
            || self.curve.is_empty()
            || (self.curve.last().unwrap()[0] * self.mwh / self.mw - 1.).abs() > 1e-9
        {
            return Err("invalid plant or curve endpoint".into());
        }
        let mut prev = [0.; 3];
        for &[r, c, d] in &self.curve {
            if ![r, c, d].into_iter().all(positive)
                || c > 1.
                || d > 1.
                || r <= prev[0]
                || r * c <= prev[1]
                || r / d <= prev[2]
            {
                return Err("non-monotone AC/DC curve".into());
            }
            prev = [r, r * c, r / d];
        }
        Ok(())
    }
    fn check(&self, m: &Market) -> Result<(), String> {
        if !positive(m.ambient_k)
            || !m.da.is_finite()
            || !m.rt.is_finite()
            || m.fixed_da
                .is_some_and(|v| !v.is_finite() || v.abs() > self.mw)
            || m.capacity
                .iter()
                .chain(&m.mileage_price)
                .any(|v| !v.is_finite())
            || m.limit
                .iter()
                .chain(&m.sustain)
                .chain(&m.mileage)
                .chain(&m.duty)
                .any(|v| !v.is_finite() || *v < 0.)
            || m.duty.iter().sum::<f64>() > 1.
            || !((m.da - m.rt) * self.hours).is_finite()
            || !(0..4).all(|j| (m.price(j) * self.hours).is_finite())
        {
            return Err("invalid market interval".into());
        }
        Ok(())
    }
    /// Perfect foresight over the supplied intervals.
    pub fn solve(&self, market: &[Market]) -> Result<Report, String> {
        self.run(market, |_| market, true, None)
    }
    /// Ordered signal overrides duty. Mileage ratios remain settlement inputs.
    pub fn solve_signal(&self, market: &[Market], signal: &[Vec<Pulse>]) -> Result<Report, String> {
        if signal.len() != market.len()
            || signal.iter().any(|v| {
                v.iter()
                    .any(|p| !positive(p.fraction) || !(-1.0..=1.).contains(&p.signal))
                    || (v.iter().map(|p| p.fraction).sum::<f64>() - 1.).abs() > 1e-12
            })
        {
            return Err("invalid AGC signal or interval coverage".into());
        }
        self.run(market, |_| market, true, Some(signal))
    }
    /// Each vintage starts at the current interval. Current limits and DA locks
    /// must be known. Realized activation and prices can differ.
    pub fn mpc(&self, actual: &[Market], vintages: &[Vec<Market>]) -> Result<Report, String> {
        if actual.len() != vintages.len() {
            return Err("missing forecast vintage".into());
        }
        self.run(actual, |i| &vintages[i], false, None)
    }
    fn run<'a>(
        &self,
        actual: &[Market],
        forecast: impl Fn(usize) -> &'a [Market],
        perfect: bool,
        signal: Option<&[Vec<Pulse>]>,
    ) -> Result<Report, String> {
        self.validate()?;
        if actual.is_empty() {
            return Err("empty horizon".into());
        }
        let mut history = History {
            soc: vec![self.initial_soc],
            open: vec![self.initial_soc],
            hours: vec![0.],
            throughput: vec![0.],
            k: self.initial_k,
            calendar: 0.,
        };
        let mut peak_kelvin = self.initial_k;
        let mut rainflow_cuts = 0;
        let mut capacity_revenue = 0.;
        let mut mileage_revenue = 0.;
        let mut activation_revenue = 0.;
        let min_eta = self.curve.iter().map(|v| v[2]).fold(1., f64::min);
        let mut awards = Vec::with_capacity(actual.len());
        while awards.len() < actual.len() {
            let i = awards.len();
            let f = forecast(i);
            if f.is_empty() || f.len() > actual.len() - i {
                return Err("invalid forecast length".into());
            }
            for m in f {
                self.check(m)?
            }
            let m = &actual[i];
            self.check(m)?;
            if f[0].limit != m.limit || f[0].sustain != m.sustain || f[0].fixed_da != m.fixed_da {
                return Err("current physical inputs or commitments disagree".into());
            }
            let (plans, cuts) = self.optimize(f, &history, signal)?;
            rainflow_cuts += cuts;
            for plan in plans.into_iter().take(if perfect { f.len() } else { 1 }) {
                let m = &actual[awards.len()];
                let mut revenue = m.da * plan.da + m.rt * (plan.base - plan.da);
                for (j, quantity) in plan.anc.iter().enumerate() {
                    revenue += quantity * m.price(j);
                    capacity_revenue += quantity * m.capacity[j] * self.hours;
                    if j >= 2 {
                        mileage_revenue +=
                            quantity * m.mileage_price[j - 2] * m.mileage[j - 2] * self.hours;
                    }
                }
                let foot = (0..3).map(|j| plan.anc[j] * m.sustain[j]).sum::<f64>() / min_eta;
                let head = plan.anc[3] * m.sustain[3];
                let defaults = m.default_pulses();
                let pulses = signal.map_or(&defaults[..], |v| &v[awards.len()][..]);
                for &Pulse { fraction, signal } in pulses {
                    if fraction <= 0. {
                        continue;
                    }
                    let ac = plan.base + signal * plan.anc[if signal >= 0. { 2 } else { 3 }];
                    let h = self.hours * fraction;
                    let dc = self.dc_power(ac)?;
                    let activation = (ac - plan.base) * m.rt * fraction;
                    revenue += activation;
                    activation_revenue += activation * self.hours;
                    let s = *history.soc.last().unwrap();
                    let next = s - h * dc / self.mwh;
                    if !(-1e-6..=1.000001).contains(&next) {
                        return Err("SoC tolerance exceeded".into());
                    }
                    let k = self
                        .aging
                        .temperature(history.k, m.ambient_k, (dc - ac).max(0.), h);
                    history.calendar +=
                        self.aging
                            .calendar((k + history.k) / 2., (s + next) / 2., h);
                    if foot > self.mwh * next + 1e-6 || head > self.mwh * (1. - next) + 1e-6 {
                        return Err(format!("reserve shortfall at interval {}", awards.len()));
                    }
                    peak_kelvin = peak_kelvin.max(k);
                    history.k = k;
                    let next = next.clamp(0., 1.);
                    if !perfect && self.replacement_cost * self.aging.full_cycle > 0. {
                        crate::rain::advance(&mut history.open, next);
                    }
                    history.soc.push(next);
                    history.hours.push(history.hours.last().unwrap() + h);
                    history
                        .throughput
                        .push(history.throughput.last().unwrap() + h * dc.abs() / self.mwh);
                }
                awards.push(Award {
                    da: plan.da,
                    rt: plan.base - plan.da,
                    ancillary: plan.anc,
                    soc: *history.soc.last().unwrap(),
                    kelvin: history.k,
                    revenue: revenue * self.hours,
                });
            }
        }
        let cycle_fade = Rainflow::default().fade(
            &history.soc,
            &history.hours,
            &history.throughput,
            self.aging,
        )?;
        let revenue = awards.iter().map(|a| a.revenue).sum::<f64>();
        let net = revenue - self.replacement_cost * (cycle_fade + history.calendar);
        if ![
            net,
            capacity_revenue,
            mileage_revenue,
            activation_revenue,
            peak_kelvin,
            history.throughput.last().unwrap() * self.mwh,
        ]
        .iter()
        .all(|v| v.is_finite())
        {
            return Err("nonfinite settlement".into());
        }
        Ok(Report {
            awards,
            cycle_fade,
            calendar_fade: history.calendar,
            revenue,
            net,
            peak_kelvin,
            rainflow_cuts,
            capacity_revenue,
            mileage_revenue,
            activation_revenue,
            throughput_mwh: history.throughput.last().unwrap() * self.mwh,
        })
    }
}
struct History {
    open: Vec<f64>,
    soc: Vec<f64>,
    hours: Vec<f64>,
    throughput: Vec<f64>,
    k: f64,
    calendar: f64,
}
struct Plan {
    da: f64,
    base: f64,
    anc: [f64; 4],
}
struct Vars {
    da: Col,
    base: Col,
    anc: [Col; 4],
}
impl Market {
    fn price(&self, j: usize) -> f64 {
        self.capacity[j]
            + if j >= 2 {
                self.mileage_price[j - 2] * self.mileage[j - 2]
            } else {
                0.
            }
    }
}

impl Plant {
    // Replay the measured duty cycle independently of the MILP selectors.
    fn dc_power(&self, ac: f64) -> Result<f64, String> {
        let rate = ac.abs() / self.mwh;
        let (mut x, mut y) = (0., 0.);
        for &[r, c, d] in &self.curve {
            let dc = if ac < 0. { -r * c } else { r / d };
            if rate <= r || (r * self.mwh - self.mw).abs() < 1e-8 && ac.abs() <= self.mw + 1e-6 {
                return Ok(self.mwh * (y + (dc - y) * (rate - x) / (r - x)));
            }
            (x, y) = (r, dc);
        }
        Err("AC power outside curve".into())
    }
    // Disjunctive line segments enforce the true conversion graph even
    // with negative prices. One active segment, fraction in [0, selector].
    fn convert(&self, p: &mut RowProblem, ac: Col, h: f64) -> Col {
        let dc = p.add_column(0., f64::NEG_INFINITY..);
        let mut a = vec![(ac, -1.)];
        let mut b = vec![(dc, -1.)];
        let mut selectors = Vec::new();
        let cost = self.replacement_cost * self.aging.full_cycle * self.aging.rate_factor * h * 0.5;
        if cost == 0. && self.curve.iter().all(|k| k[1] == 1. && k[2] == 1.) {
            p.add_row(0.0..=0., [(dc, 1.), (ac, -1.)]);
            return dc;
        }
        for sign in [-1., 1.] {
            let mut last = [0.; 3];
            for &[r, c, d] in &self.curve {
                let x = sign * r * self.mwh;
                let y = if sign < 0. { x * c } else { x / d };
                let q = (y / self.mwh).powi(2);
                let z = p.add_integer_column(-cost * last[2], 0..=1);
                let t = p.add_column(-cost * (q - last[2]), 0.0..=1.);
                selectors.push((z, 1.));
                p.add_row(..=0., [(t, 1.), (z, -1.)]);
                a.extend([(z, last[0]), (t, x - last[0])]);
                b.extend([(z, last[1]), (t, y - last[1])]);
                last = [x, y, q];
            }
        }
        p.add_row(1.0..=1., selectors);
        p.add_row(0.0..=0., a);
        p.add_row(0.0..=0., b);
        dc
    }
    fn optimize(
        &self,
        market: &[Market],
        history: &History,
        signal: Option<&[Vec<Pulse>]>,
    ) -> Result<(Vec<Plan>, usize), String> {
        let mut p = RowProblem::default();
        let (power, h, e) = (self.mw, self.hours, self.mwh);
        let a = self.aging;
        let min_eta = self.curve.iter().map(|v| v[2]).fold(1., f64::min);
        let s0 = *history.soc.last().unwrap();
        let mut soc = p.add_column(0., s0..=s0);
        let mut temp = p.add_column(0., history.k..=history.k);
        let mut states = Vec::new();
        let mut vars = Vec::new();
        let lossless = self.curve.iter().all(|k| k[1] == 1. && k[2] == 1.)
            && (self.replacement_cost == 0. || (a.full_cycle == 0. && a.annual == 0.));
        for (i, m) in market.iter().enumerate() {
            let da = p.add_column(
                (m.da - m.rt) * h,
                m.fixed_da.map_or(-power..=power, |x| x..=x),
            );
            let defaults = m.default_pulses();
            let pulses = signal.map_or(&defaults[..], |v| &v[i][..]);
            let base = p.add_column(if lossless { m.rt * h } else { 0. }, -power..=power);
            p.add_row(-power..=power, [(base, 1.), (da, -1.)]);
            let mut activation = [0.; 4];
            if lossless {
                for pulse in pulses {
                    activation[if pulse.signal > 0. { 2 } else { 3 }] +=
                        pulse.signal * pulse.fraction;
                }
            }
            let anc = std::array::from_fn(|j| {
                p.add_column(
                    (m.price(j) + activation[j] * m.rt) * h,
                    0.0..=m.limit[j].min(power),
                )
            });
            let [spin, ns, up, down] = anc;
            p.add_row(..=power, [(base, 1.), (spin, 1.), (ns, 1.), (up, 1.)]);
            p.add_row(-power.., [(base, 1.), (down, -1.)]);

            let reserve = |p: &mut RowProblem, s: Col| {
                p.add_row(
                    0.0..,
                    [
                        (s, e),
                        (spin, -m.sustain[0] / min_eta),
                        (ns, -m.sustain[1] / min_eta),
                        (up, -m.sustain[2] / min_eta),
                    ],
                );
                p.add_row(..=e, [(s, e), (down, m.sustain[3])]);
            };
            reserve(&mut p, soc);
            let start = soc;
            let (mut elapsed, mut u, mut d) = (0., 0., 0.);
            for &Pulse { fraction, signal } in pulses {
                if fraction <= 0. {
                    continue;
                }
                let dt = fraction * h;
                if lossless {
                    // Substitute intermediate energy directly into the
                    // two reserve constraints, eliminating pulse variables.
                    elapsed += dt;
                    u += signal.max(0.) * dt;
                    d += signal.min(0.) * dt;
                    p.add_row(
                        0.0..,
                        [
                            (start, e),
                            (base, -elapsed),
                            (spin, -m.sustain[0]),
                            (ns, -m.sustain[1]),
                            (up, -u - m.sustain[2]),
                            (down, -d),
                        ],
                    );
                    p.add_row(
                        ..=e,
                        [
                            (start, e),
                            (base, -elapsed),
                            (up, -u),
                            (down, m.sustain[3] - d),
                        ],
                    );
                } else {
                    let ac = p.add_column(m.rt * dt, -power..=power);
                    let reg = if signal >= 0. { up } else { down };
                    p.add_row(0.0..=0., [(ac, 1.), (base, -1.), (reg, -signal)]);
                    let dc = self.convert(&mut p, ac, dt);
                    let next = p.add_column(0., 0.0..=1.);
                    p.add_row(0.0..=0., [(next, 1.), (soc, -1.), (dc, dt / e)]);
                    let k = p.add_column(0., 0.0..);
                    let decay = (-dt / a.tau_hours).exp();
                    let response = -(-dt / a.tau_hours).exp_m1();
                    let heat = response * a.thermal_k_per_mw;
                    let bias = response * m.ambient_k;
                    p.add_row(
                        bias..=bias,
                        [(k, 1.), (temp, -decay), (dc, -heat), (ac, heat)],
                    );
                    // Tangent envelope of exp(linearized Arrhenius + SoC stress).
                    if a.annual * self.replacement_cost > 0. {
                        let loss =
                            p.add_column(-self.replacement_cost * a.annual * dt / 8760., 0.0..);
                        let beta = a.activation_j_mol / 8.314462618 / 298.15_f64.powi(2);
                        for n in -12..=16 {
                            let z = n as f64 / 4.;
                            let v = z.exp();
                            let rhs = v * (1. - z - beta * 298.15 - a.soc_factor * 0.5);
                            p.add_row(
                                rhs..,
                                [
                                    (loss, 1.),
                                    (temp, -v * beta / 2.),
                                    (k, -v * beta / 2.),
                                    (soc, -v * a.soc_factor / 2.),
                                    (next, -v * a.soc_factor / 2.),
                                ],
                            );
                        }
                    }
                    states.push(next);
                    soc = next;
                    temp = k;
                    reserve(&mut p, soc);
                }
            }
            if lossless {
                soc = p.add_column(0., 0.0..=1.);
                p.add_row(
                    0.0..=0.,
                    [(soc, e), (start, -e), (base, elapsed), (up, u), (down, d)],
                );
            }
            vars.push(Vars { da, base, anc });
        }
        if let Some(t) = self.terminal_soc {
            p.add_row(t..=t, [(soc, 1.)]);
        }
        let wear = p.add_column(-1., 0.0..);
        let scale = self.replacement_cost * a.full_cycle;
        let mut rain = Rainflow::default();
        // Closed cycles add a constant to every candidate. Carry only
        // unresolved reversals into the next MPC solve.
        let mut x = history.open.clone();
        let offset = x.len();
        let mut g = vec![0.; offset + states.len()];
        let mut model = p
            .try_optimise(Sense::Maximise)
            .map_err(|err| format!("invalid model {err:?}"))?;
        model.set_option("mip_rel_gap", 1e-7);
        model.set_option("threads", 1);
        for cuts in 0..256 {
            let solved = model
                .try_solve()
                .map_err(|err| format!("solver error {err:?}"))?;
            if solved.status() != HighsModelStatus::Optimal {
                return Err(format!("solver status {:?}", solved.status()));
            }
            let solution = solved.get_solution();
            let val = |c: Col| solution.columns()[c.index()];
            if scale > 0. {
                x.truncate(offset);
                x.extend(states.iter().map(|&s| val(s)));
                g.fill(0.);
                let mut cost = 0.;
                rain.count(&x, |cy| {
                    let (i, j) = (cy.start, cy.end);
                    let d = x[j] - x[i];
                    let (v, slope) = a.stress(d.abs());
                    let w = cy.weight * self.replacement_cost;
                    cost += w * v;
                    g[j] += w * slope * d.signum();
                    g[i] -= w * slope * d.signum();
                });
                if cost - val(wear) > 1e-5 + cost * 1e-8 {
                    let mut row = vec![(wear, 1.)];
                    let mut rhs = cost;
                    for (i, &s) in states.iter().enumerate() {
                        let u = g[offset + i];
                        rhs -= u * x[offset + i];
                        row.push((s, -u));
                    }
                    model = solved.into();
                    model
                        .try_add_row(rhs.., row)
                        .map_err(|e| format!("invalid rainflow cut {e:?}"))?;
                    continue;
                }
            }
            return Ok((
                vars.iter()
                    .map(|v| Plan {
                        da: val(v.da),
                        base: val(v.base),
                        anc: v.anc.map(val),
                    })
                    .collect(),
                cuts,
            ));
        }
        Err("rainflow cut limit reached".into())
    }
}
