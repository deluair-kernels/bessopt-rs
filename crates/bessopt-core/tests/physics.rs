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

#[test]
fn ordered_agc_reserves_bind_inside_interval() {
    let mut p = plant();
    p.terminal_soc = Some(0.5);
    let mut a = m(0.);
    a.limit = [0., 0., 1., 1.];
    a.capacity = [0., 0., 99., 99.];
    a.mileage_price = [1., 1.];
    a.mileage = [1., 1.];
    a.sustain = [0., 0., 1., 1.];
    let pulse = |signal| Pulse {
        fraction: 0.5,
        signal,
    };
    for dir in [1., -1.] {
        let path = vec![pulse(dir), pulse(-dir)];
        let r = p.solve_signal(&[a], &[path]).unwrap();
        near(r.revenue, 160.);
        near(r.capacity_revenue, 158.4);
        near(r.mileage_revenue, 1.6);
        near(r.throughput_mwh, 0.8);
        near(r.awards[0].ancillary[if dir > 0. { 2 } else { 3 }], 0.6);
        near(r.awards[0].soc, 0.5);
    }
    a.duty = [0.5, 0.5];
    near(p.solve(&[a]).unwrap().revenue, 160.);
    p.replacement_cost = 1.;
    near(p.solve(&[a]).unwrap().revenue, 160.);
    assert!(p.solve_signal(&[a], &[vec![pulse(1.)]]).is_err());
    assert!(p
        .solve_signal(&[a], &[vec![pulse(2.), pulse(-1.)]])
        .is_err());
}

#[test]
fn partial_activation_and_surprise_shortfall() {
    let mut a = m(10.);
    a.limit = [0., 0., 1., 1.];
    a.capacity = [0., 0., 100., 100.];
    a.sustain = [0., 0., 1., 1.];
    let mut p = plant();
    p.terminal_soc = Some(0.5);
    let r = p
        .solve_signal(
            &[a],
            &[vec![Pulse {
                fraction: 1.,
                signal: 0.35,
            }]],
        )
        .unwrap();
    near(r.activation_revenue, 3.5);
    near(r.throughput_mwh, 0.);
    let mut actual = a;
    actual.duty = [0.5, 0.5];
    assert!(p
        .mpc(&[actual], &[vec![a]])
        .unwrap_err()
        .contains("reserve shortfall"));
}

#[test]
fn cohort_sizing_and_small_shortfall() {
    let y = augment_vintages(100., 100., 1., &[0.1, 0.2]).unwrap();
    near(y[0].added_mwh, 10.);
    near(y[1].before_add_mwh, 81.);
    near(y[1].added_mwh, 19.);
    near(y[1].soh, 100. / 129.);
    assert_eq!(
        augment(100., 100. + 1e-11, 1., &[0.]).unwrap()[0].added_mwh,
        1.
    );
    assert!(augment_vintages(100., 100., 1., &[f64::NAN]).is_err());
}

#[test]
fn empirical_screen_matches_hourly_replay() {
    let mut screen = grid::Screen::default();
    for region in ["ercot", "pjm"] {
        let path = format!(
            "{}/../../data/{region}_hourly_2025.csv",
            env!("CARGO_MANIFEST_DIR")
        );
        let grid = grid::Grid::read(path).unwrap();
        assert_eq!((grid.net.len(), grid.repaired), (8760, 0));
        let x = grid.daily_requests(5000., 0.95).unwrap();
        let durations: [f64; 24] = std::array::from_fn(|i| 1. + i as f64 * 0.5);
        let mut out = [0.; 24];
        screen.damage(&x, &durations, &mut out).unwrap();
        for (hours, damage) in durations.into_iter().zip(out) {
            let mut soc = vec![0.5];
            for request in &x {
                soc.push((soc.last().unwrap() + request / hours).clamp(0., 1.));
            }
            let mut reference = 0.;
            Rainflow::default().count(&soc, |c| reference += c.weight * c.range * c.range);
            assert!((damage - reference).abs() < 1e-10);
        }
    }
    let mut out = [1.];
    screen.damage(&[0.; 48], &[2.], &mut out).unwrap();
    assert_eq!(out, [0.]);
    assert!(screen.damage(&[1.], &[0.], &mut out).is_err());
    assert!(screen.damage(&[f64::NAN], &[2.], &mut out).is_err());
}

#[test]
fn grid_identity_and_gaps() {
    let file =
        |ext: &str| std::env::temp_dir().join(format!("bessopt-{}.{}", std::process::id(), ext));
    let csv = file("csv");
    let json = file("json");
    let header = "hour_idx,lst_timestamp,demand_mw,wind_mw,solar_mw,vre_mw";
    std::fs::write(
        &csv,
        format!("{header}\n0,2025-01-01 00:00,100,NaN,2,5\n1,2025-01-01 01:00,85,10,2,"),
    )
    .unwrap();
    let g = grid::Grid::read(&csv).unwrap();
    assert_eq!(g.repaired, 2);
    assert_eq!(g.net, [95., 73.]);
    assert!(g.forecast(24).is_err());
    assert!(g.daily_requests(50., 0.9).is_err());
    std::fs::write(&json,r#"[{"hour_idx":0,"lst_timestamp":"2025-01-01 00:00","demand_mw":100,"wind_mw":3,"solar_mw":null,"vre_mw":5}]"#).unwrap();
    assert_eq!(grid::Grid::read(&json).unwrap().solar, [2.]);
    for bad in [
        "2,2025-01-01 01:00,1,2,3,5",
        "1,2025-01-01 01:00,NA,2,3,5",
        "1,2025-01-01 01:00,1,2,3,6",
        "1,2025-01-01 01:00,1,,,5",
        "1,2025-01-01 00:00,1,2,3,5",
        "1,2025-01-01 02:00,1,2,3,5",
    ] {
        std::fs::write(
            &csv,
            format!("{header}\n0,2025-01-01 00:00,100,3,2,5\n{bad}"),
        )
        .unwrap();
        assert!(grid::Grid::read(&csv).is_err());
    }
    std::fs::remove_file(csv).unwrap();
    std::fs::remove_file(json).unwrap();
}
