# Codebase ledger

| Path | Responsibility |
|---|---|
| `crates/bessopt-core/src/dispatch.rs` | Market validation, HiGHS LP/MILP, rainflow support planes, vintage selection, independent AC/DC replay, settlement |
| `crates/bessopt-core/src/rain.rs` | Indexed reversal stack, weighted cycle loss, allocation-free quadratic kernel with caller scratch |
| `crates/bessopt-core/src/lib.rs` | Stress interpolation, thermal response, calendar fade, block augmentation |
| `crates/bessopt-cli/src/main.rs` | Strict numeric inputs and award CSV |
| `crates/bessopt-cli/src/{bench,dispatch_bench}.rs` | In-process warmups and timed samples |
| `benchmarks/{reference.c,check.py}` | Independent C and Python rainflow, SciPy constraint matrix, timing and parity assertions |
| `scripts/verify.sh` | Local workflow exclusion, formatting, lint, release tests, release binaries, references and JSON regeneration |

## Verification receipt

The publication run of `scripts/verify.sh` exited 0. All 13 integration tests passed. [Results](../benchmarks/results.json) retain raw nanoseconds, checksums, host and compiler versions.

- Cycle ranges conserve variation on all 4,096 six-point histories over four levels. The blocked kernel agrees with indexed counting across 31 periods and all prefix lengths from 0 through 257.
- Nested cycles preserve endpoint indices and residual weights. A five-interval depth-priced solve matches exhaustive enumeration of 625 candidate paths. An analytical two-interval optimum confirms wear changes dispatch.
- Market tests cover reserve competition, depleted storage, asymmetric AGC, realized activation errors, locked DA settlement, imperfect forecasts and infeasible targets.
- Physics tests cover negative-price conversion, partial-load heat, calendar reference temperature, rate and mean-SoC multipliers, and two annual additions.
- SciPy independently checks equality residuals, bounds, inequality residuals and 24-hour revenue within 1e−6. All 27 timed rainflow values match exactly. The release benchmark excludes compilation and process startup.

The support-plane certificate concerns the convex depth term. The optimizer freezes realized MPC history when forming cuts. The replay calculation includes cycle-specific stress multipliers. No field calibration, warranty certification or cross-market tariff validation is implied.
