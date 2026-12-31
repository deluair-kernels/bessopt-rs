#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .github/workflows ]] && find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print | grep -q .; then
  echo "Hosted workflows are forbidden" >&2
  exit 1
fi
python_bin="$(command -v python3)"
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
clang -O3 benchmarks/reference.c -o target/reference -lm
"$python_bin" benchmarks/check.py
