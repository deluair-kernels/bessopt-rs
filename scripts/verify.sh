#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .github/workflows ]] && find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print | grep -q .; then
  echo "Hosted workflows are forbidden" >&2
  exit 1
fi
junk=$(git ls-files | grep -E '(^|/)(\.(status|prompt\.txt|runner\.sh|run\.log|events\.jsonl|last\.md)$|target/|__pycache__/)|\.(DONE|log|dta)$' || true)
if [[ -n "$junk" ]]; then
  echo "Tracked runner or generated files: $junk" >&2
  exit 1
fi
python_bin="${PYTHON:-/tmp/sota-venv/bin/python}"
if [[ ! -x "$python_bin" ]]; then python_bin="$(command -v python3)"; fi
export RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=native"
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 VECLIB_MAXIMUM_THREADS=1
if ! command -v cmake >/dev/null; then
  if [[ ! -x target/buildenv/bin/cmake ]]; then
    python3 -m venv target/buildenv
    target/buildenv/bin/pip install 'cmake<4'
  fi
  export PATH="$PWD/target/buildenv/bin:$PATH"
fi
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked --bins
clang -O3 -mcpu=native benchmarks/reference.c -o target/reference -lm
"$python_bin" benchmarks/check.py
"$python_bin" benchmarks/tables.py
