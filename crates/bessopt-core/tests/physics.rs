use bessopt_core::*;
fn plant() -> Plant {
    Plant {
        mw: 1.,
        mwh: 2.,
        initial_soc: 0.5,
        initial_k: 298.15,
        hours: 1.,
        terminal_soc: None,
        curve: vec![[0.5, 1., 1.]],
        replacement_cost: 0.,
        aging: Aging {
            full_cycle: 0.001,
            exponent: 2.,
            segments: 16,
            rate_factor: 0.,
            soc_factor: 0.,
            annual: 0.02,
            activation_j_mol: 30000.,
            thermal_k_per_mw: 3.,
            tau_hours: 2.,
        },
    }
}
fn m(price: f64) -> Market {
    Market {
        ambient_k: 298.15,
        da: price,
        rt: price,
        ..Default::default()
    }
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-6, "{x} != {y}")
}
#[test]
fn nested() {
    let mut r = Rainflow::default();
    let mut c = vec![];
    r.count(&[0., 1., 1., 0.5, 0.75, 0.], |cy| {
        c.push((cy.start, cy.end, cy.weight))
    });
    assert_eq!(c, [(3, 4, 1.), (0, 2, 0.5), (2, 5, 0.5)]);
}
#[test]
fn variation() {
    let mut r = Rainflow::default();
    for mut code in 0..4096 {
        let x: [f64; 6] = std::array::from_fn(|_| {
            let v = code % 4;
            code /= 4;
            v as f64
        });
        let mut v = 0.;
        r.count(&x, |c| v += 2. * c.weight * (x[c.end] - x[c.start]).abs());
        near(v, x.windows(2).map(|p| (p[0] - p[1]).abs()).sum())
    }
}
#[test]
fn wear_changes_dispatch() {
    let mut p = plant();
    p.initial_soc = 0.;
    p.terminal_soc = Some(0.);
    p.replacement_cost = 100000.;
    let r = p.solve(&[m(0.), m(25.)]).unwrap();
    near(r.awards[0].soc, 0.25);
    near(r.net, 6.25 - 100000. * r.calendar_fade);
}
#[test]
fn reserves() {
    let mut a = m(0.);
    a.limit = [0.2, 0.5, 1., 1.];
    a.capacity = [20., 10., 0., 1.];
    a.mileage_price = [3., 2.];
    a.mileage = [5., 1.];
    a.sustain = [1., 1., 1., 2.];
    let mut p = plant();
    p.terminal_soc = Some(0.5);
    let r = p.solve(&[a]).unwrap();
    for (x, y) in r.awards[0].ancillary.iter().zip([0.2, 0., 0.8, 0.5]) {
        near(*x, y)
    }
    near(r.revenue, 17.5);
    p.initial_soc = 0.;
    p.terminal_soc = None;
    near(p.solve(&[a]).unwrap().awards[0].ancillary[2], 0.);
}
#[test]
fn agc_energy() {
    let mut a = m(10.);
    a.limit = [0., 0., 1., 1.];
    a.capacity = [0., 0., 100., 100.];
    a.duty = [0.3, 0.1];
    let r = plant().solve(&[a]).unwrap();
    near(r.awards[0].soc, 0.4);
    near(r.revenue, 202.);
}
#[test]
fn forecast_error() {
    let mut p = plant();
    p.initial_soc = 0.;
    p.terminal_soc = Some(0.);
    let a = [m(20.), m(80.)];
    near(p.solve(&a).unwrap().revenue, 60.);
    near(
        p.mpc(&a, &[vec![m(20.), m(10.)], vec![m(80.)]])
            .unwrap()
            .revenue,
        0.,
    );
}
#[test]
fn fixed_da() {
    let mut a = m(50.);
    a.fixed_da = Some(0.4);
    a.da = 30.;
    near(plant().solve(&[a]).unwrap().revenue, 42.);
}
#[test]
fn negative_price() {
    let mut p = plant();
    p.curve = vec![[0.25, 0.95, 0.95], [0.5, 0.88, 0.9]];
    p.terminal_soc = Some(0.5);
    near(p.solve(&[m(-100.)]).unwrap().revenue, 0.);
    p.terminal_soc = Some(0.7375);
    let r = p.solve(&[m(-100.)]).unwrap();
    near(r.revenue, 50.);
    assert!(r.awards[0].kelvin > 298.15);
}
#[test]
fn physics() {
    let mut a = plant().aging;
    near(a.calendar(298.15, 0.5, 8760.), 0.02);
    assert!(a.calendar(310., 0.5, 8760.) > 0.02);
    a.rate_factor = 1.;
    a.soc_factor = 2.;
    near(
        Rainflow::default()
            .fade(&[0.5, 1.], &[0., 1.], &[0., 0.5], a)
            .unwrap(),
        0.000125 * 1.5 * 0.5_f64.exp(),
    );
    let y = augment(100., 95., 4., &[0.1, 0.1]).unwrap();
    near(y[0].added_mwh, 8.);
    near(y[1].soh, 96.2 / 116.);
}
#[test]
fn errors() {
    let mut p = plant();
    p.initial_soc = 0.;
    p.terminal_soc = Some(1.);
    assert!(p.solve(&[m(0.)]).is_err());
    assert!(p.solve(&[m(f64::NAN)]).is_err());
    assert!(p.mpc(&[m(1.)], &[]).is_err());
}

#[test]
fn blocked_kernel_matches_general_counter() {
    let mut scratch = [0.; 257];
    let mut rf = Rainflow::with_capacity(257);
    for period in 2..33 {
        let x: Vec<_> = (0..257)
            .map(|i| ((i * i * 11 + i * 5) % period) as f64)
            .collect();
        for len in 0..=257 {
            let mut sum = 0.;
            rf.count(&x[..len], |c| sum += c.range * c.range * c.weight);
            assert_eq!(sum, squared_ranges(&x[..len], &mut scratch));
        }
    }
}

#[test]
fn realized_duty_is_replayed() {
    let mut f = m(0.);
    f.limit = [0., 0., 1., 1.];
    f.capacity = [0., 0., 100., 100.];
    let mut actual = f;
    actual.duty = [0.25, 0.];
    let r = plant().mpc(&[actual], &[vec![f]]).unwrap();
    near(r.awards[0].soc, 0.375);
}

#[test]
fn depth_cost_matches_grid_search() {
    let mut p = plant();
    p.aging.annual = 0.;
    p.aging.segments = 4;
    p.replacement_cost = 80000.;
    p.terminal_soc = Some(0.5);
    let prices = [-5., 60., 15., 75., 20.];
    let mut best = f64::NEG_INFINITY;
    for mut code in 0..625 {
        let mut x = [0.5; 6];
        for s in &mut x[1..5] {
            *s = (code % 5) as f64 / 4.;
            code /= 5;
        }
        if x.windows(2).any(|v| (v[1] - v[0]).abs() > 0.5) {
            continue;
        }
        let revenue: f64 = x
            .windows(2)
            .zip(prices)
            .map(|(v, price)| 2. * (v[0] - v[1]) * price)
            .sum();
        best = best.max(revenue - 80. * squared_ranges(&x, &mut [0.; 6]));
    }
    near(p.solve(&prices.map(m)).unwrap().net, best);
}
