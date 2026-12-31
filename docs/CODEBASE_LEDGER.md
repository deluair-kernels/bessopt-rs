# Codebase ledger

## Model and data

| Path | Responsibility |
|---|---|
| `data/MANIFEST.md`, `data/*.csv` | Staged 2025 ERCOT and PJM hourly observations and their provenance limits |
| `crates/bessopt-core/src/grid.rs` | CSV and JSON ingestion, clock continuity, renewable identity, daily balancing requests and reusable duration screen |
| `crates/bessopt-core/src/forecast.rs` | Fixed-window SVD regression, estimability, leverage, robust standard errors and out-of-sample scoring |
| `crates/bessopt-core/src/dispatch.rs` | HiGHS LP/MILP, ordered activation, per-pulse reserves, rolling forecast execution, settlement, thermal and aging replay |
| `crates/bessopt-core/src/rain.rs` | Indexed rainflow stack, incremental unresolved reversals, weighted loss, quadratic range kernel and saturated storage paths |
| `crates/bessopt-core/src/lib.rs` | Depth interpolation, thermal response, calendar stress and whole-block sizing by year or installation age |
| `crates/bessopt-cli/src/{input,main}.rs` | Numeric row formats, operating modes, award CSV and diagnostics |
| `examples/` | Two-interval lossy plant, signed signal, market and fade inputs |

## Reproduction

Run `./scripts/verify.sh` from the checkout. Verification is local. It rejects hosted workflows and tracked runner debris, checks formatting and release Clippy, executes tests, builds the release binaries and Clang reference, then regenerates [results](../benchmarks/results.json) and the marked README tables. Timings change on rerun.

| Path | Evidence |
|---|---|
| `crates/bessopt-core/tests/physics.rs` | 18 integration tests for market, wear, physics, sizing, parsing and empirical replay |
| `crates/bessopt-core/src/rain.rs` | Unit test of future incremental damage after compressing measured MPC history |
| `crates/bessopt-cli/src/{bench,dispatch_bench}.rs` | In-process Rust runs for duration screening and dispatch |
| `benchmarks/reference.c`, `benchmarks/reference.R` | Independent implementations of same-sign aggregation, saturation and three-point reduction |
| `benchmarks/check.py` | Checksums, hourly calendars, NumPy, statsmodels, SciPy, timing collection, feasibility and signal smoke test |
| `benchmarks/tables.py` | README tables from the saved JSON, without rerunning the benchmarks |

## Checks and interpretation

- The indexed rainflow stack conserves variation on 4,096 six-point sequences. The blocked quadratic kernel is checked on prefixes through length 257 across 31 periods. Full hourly SoC replay agrees with the compressed screen for all 48 region-duration pairs. The native benchmark verifies identical request bytes before timing.
- A depth-priced dispatch is compared with 625 enumerated paths. Other tests exercise negative prices, DA locks, unexpected activation, intermediate reserve shortfalls, reversed AGC order, partial activation, terminal feasibility and year-end additions. Ordered pulses override duty under perfect foresight. MPC uses duty forecasts.
- The SVD design has seven columns and rank six on both extracts. Python independently checks coefficients, HC0–HC3, 24-lag HAC, day CRV1–CRV3 and the seeded bootstrap. The thin basis avoids factoring nearly identical eigenvalues of a 24 by 24 residual maker. No regression standard errors are attached to optimized awards.
- Each timed workload has three warmups and nine recorded runs. The absolute parity gate is 1e−10 on each output and checksum. The SciPy comparison checks both perfect and rolling schedules against separately assembled constraints. Only the perfect-foresight LP objective is compared for optimality.
- The large workload measures a policy and rainflow statistic over observed net loads. There are no measured prices in the staged grid files. The LP uses price proxies and assumed service terms. The ordered-signal MILP is a functional check with illustrative inputs. Neither comparison measures commercial solver throughput, field-calibrated degradation or realized returns.
