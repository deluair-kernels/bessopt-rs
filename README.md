# bessopt-rs

Rust library and CLI for single-site battery dispatch across day-ahead and real-time energy, spinning and non-spinning reserve, and regulation up/down. The model uses HiGHS through the `highs` crate. The caller supplies market data, contract limits, conversion curves and cell-aging parameters.

## Build and run

Use Rust with Cargo, CMake, a C++ toolchain and libclang. Local verification also needs rustfmt, Clippy, Clang and Python 3 with NumPy and SciPy. If CMake is absent, the verification script installs it inside `target/buildenv`.

```sh
scripts/verify.sh
target/release/bessopt plant.csv curve.csv market.csv > awards.csv
target/release/bessopt plant.csv curve.csv actual.csv forecasts/ > realized.csv
target/release/bessopt augment 100 95 4 annual-fade.csv
```

Files contain finite, comma-separated numbers without headers. Blank lines and lines beginning with `#` are ignored. Units are MW, MWh, hours, kelvin and a consistent settlement currency. SoC, efficiency and losses are fractions.

| File | Fields in order |
|---|---|
| Plant, one row | usable MWh, AC MW, interval hours, initial SoC, initial K, terminal SoC (−1 for free), full replacement cost, full-cycle loss, depth exponent, segment count, rate factor, SoC factor, annual calendar loss, activation energy J/mol, thermal resistance K/MW, time constant hours |
| Curve | positive AC C-rate, charge efficiency, discharge efficiency. Ascending rates ending at MW/MWh, implicit origin |
| Market, 23 fields | DA price, RT price, DA lock flag (0/1), locked DA MW, four capacity prices, four MW caps, four sustain durations, two mileage prices, two mileage ratios, two AGC duty fractions, ambient K |
| Annual fade | one fractional loss per year, applied to surviving capacity |

Four-element groups use spin, non-spin, regulation up, regulation down order. Pairs use up then down. Energy prices are per MWh. Capacity prices and mileage price times mileage ratio are per MW-hour of award. The CLI writes dispatch CSV to stdout and revenue, cycle loss, calendar loss and net value to stderr.

Forecast file `forecasts/i.csv` starts at zero-based interval *i* and extends at most to the last actual row. MPC solves that vintage, executes its first decision, then carries measured SoC, temperature and cycle history forward. Current DA locks, caps and sustain times must agree. Actual prices, ambient conditions and duty can differ. A terminal target applies to every forecast horizon. Unexpected activation can move realized terminal SoC off target. Physical violations return an error.

## Library

Add `bessopt-core` as a path dependency from `crates/bessopt-core`. See [integration tests](crates/bessopt-core/tests/physics.rs) for complete constructors.

```rust
use bessopt_core::{Market, Plant, Report};

fn backtest(plant: &Plant, actual: &[Market], forecasts: &[Vec<Market>])
    -> Result<(Report, Report), String>
{
    let oracle = plant.solve(actual)?;
    let realized = plant.mpc(actual, forecasts)?;
    Ok((oracle, realized))
}
```

## Model

- Positive MW means injection. Baseline power is `b = DA + RT`. Each position and the baseline are bounded by inverter rating P. Available upward MW satisfy `b + spin + nonspin + up ≤ P`, and `b − down ≥ −P`. At both interval boundaries, stored energy must cover summed upward MW × sustain hours divided by minimum discharge efficiency. Free space must cover down MW × sustain hours.
- Each interval executes `b + up`, `b − down`, then `b` for fractions u, d and 1−u−d. RT settles deviations from DA including activation. Regulation earns capacity plus mileage. Binary segment selectors interpolate signed DC power between AC/DC knots, including under negative prices. Every substep enforces `s′ = s − Δt Pdc/E ∈ [0,1]`.
- A three-point rainflow stack counts closed cycles and residual half cycles. Following the convex depth-cost approach of [Xu et al.](https://arxiv.org/abs/1707.04567), the model interpolates `Φ(D) = α D^β` on equal depth intervals. At each candidate trajectory, counted endpoints receive opposite signed marginal costs. Supporting planes bound the total depth cost from below until the gap closes. This implementation uses trajectory cuts instead of virtual energy layers.
- Conversion loss heats a first-order thermal model with equilibrium `Tamb + Rth(Pdc − Pac)` and decay `exp(−Δt/τ)`. Calendar fade uses `annual × Δt/8760 × exp[Ea/R (1/298.15 − 1/T) + k(s − 0.5)]` at substep midpoint temperature and SoC.
- Dispatch prices depth wear, a piecewise-linear approximation to `α k_rate ∫ C² dt / 2` and an exponential tangent envelope with Arrhenius exponent linearized at 298.15 K. Replay evaluates the nonlinear calendar expression and sums `weight × Φ(D) × (1 + k_rate C) × exp[k(mean_soc − 0.5)]`. C is average absolute DC C-rate over each counted span. Mean SoC is the endpoint average. Net value deducts both replay losses times replacement cost.
- `augment(initial, target, block, losses)` adds whole MWh blocks at each year end to restore target energy. SoH equals surviving MWh divided by cumulative installed MWh.

## Measurements

[Raw timings and environment](benchmarks/results.json) on Apple M4, Rust 1.101.0, Apple Clang 21.0.0, Python 3.9.6, NumPy 1.26.4 and SciPy 1.11.1. Each median uses nine in-process runs after three warmups. Speedup is reference time divided by Rust time.

| Workload | Rust | Reference | Speedup |
|---|---:|---:|---:|
| Rainflow, 1,048,577 samples | 0.672333 ms | Clang -O3 0.870000 ms | 1.29× |
| Same rainflow | 0.672333 ms | Python/NumPy 97.457500 ms | 144.95× |
| 24-hour lossless dispatch LP | 0.543875 ms | SciPy HiGHS 1.460083 ms | 2.68× |

The rainflow input sums four triangular waves with binary-exact scaling. All three kernels return **90.8985955119133** for weighted squared depth. Rust reuses scratch storage and scans slopes in blocks of eight. The dispatch comparison includes formulation and solve on an analytical price sweep. Both objectives agree within 1e−6. SciPy uses an independent matrix formulation. These are reproducible numerical workloads, with no claims about observed market returns or full-year MILP throughput.

## Scope

The model assumes a price taker and exogenous service limits. Unlocked positions permit DA/RT spread trading. Lock cleared DA awards for operational replay. Duty fractions approximate AGC sequencing. Reserve deployment, network constraints, bidding rules, and site-specific performance penalties require external modeling. Aging coefficients need cell-specific calibration. Replay net value can differ from the optimized surrogate. The cut loop returns an error after 256 unsuccessful passes. Long horizons and many conversion knots can be expensive. Annual sizing assumes common fractional fade across vintages and takes annual losses as input.

[Codebase ledger](docs/CODEBASE_LEDGER.md) · [MIT license](LICENSE)
