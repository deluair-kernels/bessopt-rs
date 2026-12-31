# bessopt-rs

Rust library and CLI for single-site battery scheduling. HiGHS co-optimizes day-ahead and real-time energy, spinning and non-spinning reserve, regulation capacity and mileage. The library supports perfect foresight, rolling forecasts, ordered AGC replay, degradation costs and year-end augmentation.

## 2025 ERCOT and PJM results

The [hourly files](data/MANIFEST.md) contain demand, wind and solar. Net load equals demand minus wind and solar generation. ERCOT had the larger one-hour change in net load despite its smaller peak. A lagged regression improved on last-hour persistence in ERCOT and performed worse in PJM.

<!-- measurements -->
| Grid | Mean demand MW | Mean VRE MW | Mean net MW | Peak net MW | Peak LST | Largest absolute 1 h net change MW |
|---|---:|---:|---:|---:|---|---:|
| ERCOT | 55,702.9 | 20,845.8 | 34,857.1 | 69,167 | 2025-02-20 07:00 | 15,940 |
| PJM | 96,255.0 | 6,483.6 | 89,771.4 | 150,466 | 2025-06-24 18:00 | 9,711 |

The following estimates use the observed grid inputs and the assumptions below.

| Grid | Forecast RMSE MW | Persistence RMSE MW | 2 h damage | 4 h damage | 8 h damage |
|---|---:|---:|---:|---:|---:|
| ERCOT | 3,291.7 | 3,471.9 | 406.229 | 359.244 | 265.859 |
| PJM | 2,772.6 | 2,717.5 | 459.118 | 401.320 | 283.742 |

### Same-host performance

Apple M4, rustc 1.101.0, Apple clang version 21.0.0, Python 3.12.13, NumPy 2.6.0, SciPy 1.18.1 and Rscript (R) version 4.6.2 (2026-10-29).

| Workload | Engine | Median ms | Engine time / Rust | Checksum | Absolute checksum difference | Max absolute error |
|---|---|---:|---:|---:|---:|---:|
| Duration screen | Rust | 0.117583 | 1.00× | 307.75730863102245 | 0.0 | 0.0 |
| Duration screen | Clang | 0.230000 | 1.96× | 307.75730863102245 | 0.0 | 1.1368683772161603e-13 |
| Duration screen | Python/NumPy | 8.224292 | 69.94× | 307.75730863102245 | 0.0 | 5.684341886080802e-14 |
| Duration screen | R | 22.562981 | 191.89× | 307.75730863102245 | 0.0 | 5.684341886080802e-14 |
| 24 h LP | Rust | 1.035042 | 1.00× | 521.8456492069605 | 0.0 | 0.0 |
| 24 h LP | SciPy | 1.803500 | 1.74× | 521.8456492069606 | 1.1368683772161603e-13 | 1.1368683772161603e-13 |

The ERCOT price scenario returned 521.8456 units under perfect foresight and 352.2408 with six-hour MPC. The largest constraint violation across the two schedules was 4.44e-16.
<!-- /measurements -->

### What the comparisons measure

- **Forecast.** Each region has 8,760 hours. Fit once on indices 168 through 7,007 and predict one hour ahead for the remaining 1,752 hours using observed lags. The baseline repeats the last measurement. The forecast is a separate diagnostic from the dispatch experiment.
- **Duration screen.** Simulate a 5 GW fleet tracking each day's mean net load with 95% efficiency each way. Start half full and carry SoC across days. Sweep 24 durations from 1 to 12.5 hours in half-hour increments for 420,480 region-duration-hours from 17,520 observations. Damage is the sum of squared SoC ranges weighted by rainflow cycle count. A full-depth cycle contributes one. This dimensionless index depends on the operating policy and does not measure observed capacity loss. The daily mean uses foresight.
- **Dispatch scenario.** On ERCOT's peak net-load day, use the previous day's hourly net GW as a DA price proxy and that day's net GW as RT. The six-hour MPC forecast sets future and current RT to DA, with a shrinking final horizon. Both policies trade a 1 MW, 2 MWh lossless battery with 50% initial and terminal SoC. Capacity prices, mileage, limits and activation are fixed assumptions in [check.py](benchmarks/check.py). Unlocked DA and RT positions allow spread trades. The files contain no prices or AGC telemetry. These scores are illustrative and cannot establish market returns.

[Raw measurements and environment](benchmarks/results.json) include nine in-process runs per engine after three warmups. The duration screen starts from byte-identical DC requests, includes sign grouping, SoC saturation and cycle counting, and excludes parsing and request construction. Rust and C reuse scratch, Python uses NumPy with a Python stack, and R uses base R. Both native kernels are single-threaded. Clang uses `-O3 -mcpu=native`. Rust uses native CPU tuning, optimization level 3, fat LTO and one codegen unit. The screen checksum is the mean of the 48 outputs. Every element in every run must agree with Rust within absolute 1e−10.

The LP rows compare model construction and solution in Rust and SciPy, both using HiGHS. Rust includes settlement replay. The checksum is the optimal objective. Python also checks feasibility of each Rust schedule independently. C and R implement only the duration screen. The timings exclude process startup, compilation and file I/O. They do not measure full-year MILP performance or commercial solvers.

## Run locally

Use recent stable Rust, Cargo, rustfmt, Clippy, CMake, a C++ toolchain, Clang and libclang. Verification needs Python with NumPy, SciPy and statsmodels. It uses `PYTHON` if set, then the staged scientific environment or `python3`. It runs R when `Rscript` is on PATH. If CMake is absent, verification installs it under `target/buildenv`.

```sh
./scripts/verify.sh
target/release/bessopt screen data/ercot_hourly_2025.csv 5000
target/release/bessopt forecast data/pjm_hourly_2025.csv 7008
target/release/bessopt examples/plant.csv examples/curve.csv examples/market.csv
target/release/bessopt examples/plant.csv examples/curve.csv examples/market.csv examples/signal.json
target/release/bessopt vintages 100 95 4 examples/fade.csv
target/release/bessopt augment 100 95 4 examples/fade.csv
```

### Grid input and diagnostics

`Grid::read` accepts a headered CSV or a JSON array of objects with the [manifest fields](data/MANIFEST.md). Supply contiguous integer hour indices and hourly local standard timestamps in `YYYY-MM-DD HH:00` form. Use a midnight start for calendar-day groups. Empty fields, NA, NaN, N/A and null indicate missing measurements. Use JSON null or a quoted marker in JSON. The reader reconstructs one absent renewable field using the sum identity, reports the count, and rejects missing demand, inconsistent totals, duplicate hours and gaps.

`forecast GRID SPLIT` uses GW for the response and predictors. Columns are intercept, net load lagged 1, 24 and 168 hours, then wind, solar and their sum lagged 24 hours. SVD retains singular values above machine epsilon times the training row count times the largest singular value. Both files have rank six. The last three coefficients are minimum-norm estimates and individually unidentified. Check `estimable` before interpreting standard errors.

Output includes maximum leverage, holdout RMSE in MW, HC0–HC3, Bartlett HAC with 24 lags, day-cluster CRV1–CRV3 and 999 fixed-design wild day-cluster bootstrap draws with Rademacher weights. CRV1 uses effective rank. CRV2 and CRV3 apply inverse square-root and inverse within-day residual leverage adjustments respectively. CRV3 scales the uncentered sum by (G−1)/G. These diagnostics describe the regression only.

### Dispatch input

Use numeric CSV without headers or JSON arrays of numeric rows. Blank lines and lines starting with `#` are ignored in numeric CSV. Missing or nonfinite dispatch inputs fail validation. Power, energy, time and temperature units are MW, MWh, hours and kelvin. SoC, efficiencies and fade are fractions.

| File | Fields in order |
|---|---|
| Plant, one row | usable MWh, AC MW, interval hours, initial SoC, initial K, terminal SoC (−1 for free), full replacement cost, full-cycle loss, depth exponent, segment count, rate factor, SoC factor, annual calendar loss, activation energy J/mol, thermal resistance K/MW, time constant hours |
| Curve | positive AC C-rate, charge efficiency, discharge efficiency. Ascending rates ending at MW/MWh, implicit origin |
| Market, 23 fields | DA price, RT price, DA lock flag (0/1), locked DA MW, four capacity prices, four MW caps, four sustain durations, two mileage prices, two mileage ratios, two AGC duty fractions, ambient K |
| Annual fade | one fractional loss per row |

Four-element groups follow spin, non-spin, regulation up, regulation down order. Pairs use up then down. Energy prices are per MWh. Capacity prices and mileage price times mileage ratio are per MW-hour of award. The CLI writes awards to stdout and settlement, throughput, peak temperature, cut count and losses to stderr.

An optional fourth argument selects either of two modes.

- **Signal JSON** supplies an array per interval with ordered `[fraction, signal]` pairs. Fractions must be positive and sum to one. Signals from −1 through +1 scale down or up awards. Signals replace duty fractions for perfect foresight. Mileage ratios remain independent settlement inputs.
- **Forecast directory** contains `0.csv`, `1.csv`, etc. File i starts at actual interval i and may extend through the last actual interval. MPC executes the first award from each solve. It carries measured SoC, temperature and unresolved rainflow reversals. Current DA locks, caps and sustain times must agree. Prices, ambient conditions and duty can differ. A terminal target applies to each forecast horizon. Realized activation can move final SoC off target. Physical violations return an error.

## Model and limits

Positive MW denotes injection. Baseline b equals DA plus RT. Both positions and b are bounded by inverter rating P. The upward constraint is b + spin + nonspin + up ≤ P and the downward constraint is b − down ≥ −P. At the start and after every pulse, stored energy must cover summed upward awards times sustain hours divided by minimum discharge efficiency. Free space must cover the down award times its sustain hours.

Default activation runs up, down and baseline for fractions u, d and 1−u−d. RT settles deviations from DA including activation. Binary selectors interpolate signed DC power between AC/DC knots, including under negative prices. Each substep enforces SoC within [0,1]. The lossless LP substitutes the cumulative substep energy directly into the reserve constraints.

Following the convex depth-cost approach of [Xu et al.](https://arxiv.org/abs/1707.04567), the optimizer interpolates Φ(D) = α D^β on equal depth intervals. A three-point stack counts closed cycles and residual halves. Opposite signed marginal costs on counted endpoints generate supporting planes for the depth component. HiGHS retains the model between cuts. The solver reports failure after 256 unsuccessful passes.

Conversion loss heats a first-order model with equilibrium Tamb + Rth(Pdc − Pac) and decay exp(−Δt/τ). Calendar replay evaluates annual × Δt/8760 × exp[Ea/R (1/298.15 − 1/T) + k(s − 0.5)] at midpoint temperature and SoC. Dispatch prices a piecewise-linear C-rate squared integral and an exponential tangent envelope with Arrhenius exponent linearized at 298.15 K. Replay uses weight × Φ(D) × (1 + k_rate C) × exp[k(mean_soc − 0.5)] with average absolute DC C-rate over each counted span and endpoint mean SoC. Net value subtracts replacement cost times both replay losses. The supporting-plane guarantee covers depth alone. Replay can differ from the optimized surrogate.

`augment` applies a common fractional fade by calendar year. `vintages` ages each installation separately using the supplied age profile, beginning the year after installation. Both add whole blocks at year end to restore the target. SoH is surviving MWh divided by cumulative installed MWh. Annual losses are inputs. The sizing routines do not jointly optimize capital cost and dispatch.

This is a single-site price-taker model. It omits network constraints, reserve deployment, bidding rules and site-specific penalties. Aging coefficients require calibration. Long horizons with many knots and AGC pulses can be expensive. The [examples](examples/) are illustrative plant and contract assumptions. For Rust integration use `bessopt-core` as a path dependency and see the [tests](crates/bessopt-core/tests/physics.rs).

[Codebase ledger](docs/CODEBASE_LEDGER.md) · [MIT license](LICENSE)
