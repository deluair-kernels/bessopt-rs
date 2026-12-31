"""Independent SciPy LP and NumPy reversal extraction + Python cycle stack."""
import csv
import datetime
import io
import json
import platform
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
import numpy as np
import scipy
from scipy.optimize import linprog


def output(*cmd):
    return subprocess.check_output(cmd, text=True).strip()


def linear_program():
    # Exact lossless specialization, signed energy positions and four services.
    n = 24
    t = np.arange(n)
    da = (t * 29) % 97 - 15
    rt = (t * 13) % 79 - 12
    cap = np.stack([(t * j) % 17 for j in [3, 7, 11, 13]], axis=1)
    limits = [.4, .5, .6, .7]
    hold = [.25, .5, .75, .5]
    rows, rhs, eq, b, bounds, profit, data = [], [], [], [], [], [], []
    eye = np.eye(7*n)
    for i in range(n):
        d, r, s, ns, u, dn, end = eye[7*i:7*i+7]
        start = eye[7*i-1] if i else np.zeros_like(d)
        init = 1 if i == 0 else 0
        rows.extend([d+r+s+ns+u, -d-r+dn])
        rhs.extend([1, 1])
        for energy in [start-.2*(d+r+u), start-.3*(d+r)-.2*u+.1*dn]:
            rows.extend([energy, -energy])
            rhs.extend([2-init, init])
        for state, k in [(start, init), (end, 0)]:
            rows.extend([.25*s+.5*ns+.75*u-state, .5*dn+state])
            rhs.extend([k, 2-k])
        eq.append(end-start+d+r+.2*u-.1*dn)
        b.append(init)
        bounds.extend([(-1, 1)]*2 + [(0, v) for v in limits] +
                      ([(1, 1)] if i == n-1 else [(0, 2)]))
        profit.extend([da[i], rt[i], cap[i, 0], cap[i, 1],
                       cap[i, 2]+6+.2*rt[i], cap[i, 3]+2-.1*rt[i], 0])
        data.append([da[i], rt[i], 0, 0, *cap[i], *limits, *hold,
                     2, 1, 3, 2, .2, .1, 298.15])
    result = linprog(-np.array(profit), rows, rhs, eq, b, bounds, method='highs')
    return result, rows, rhs, eq, b, bounds, data


def parity():
    times = []
    n = 24
    for run in range(12):
        start = time.perf_counter_ns()
        result, rows, rhs, eq, b, bounds, data = linear_program()
        ns = time.perf_counter_ns()-start
        assert result.success
        if run >= 3:
            times.append(ns)
    rust = [(int(t), float(v)) for t, v in
            (line.split() for line in output('target/release/dispatch-bench').splitlines())]
    assert len(rust) == 9 and all(abs(v + result.fun) < 1e-6 for _, v in rust)
    rust_times = [t for t, _ in rust]
    assert result.success
    with tempfile.TemporaryDirectory() as folder:
        paths = [Path(folder)/name for name in ['plant', 'curve', 'market']]
        paths[0].write_text('2,1,1,0.5,298.15,0.5,0,0,2,8,0,0,0,0,0,1')
        paths[1].write_text('0.5,1,1')
        np.savetxt(paths[2], data, delimiter=',')
        awards = list(csv.DictReader(io.StringIO(output('target/release/bessopt', *paths))))
    revenue = sum(float(a['revenue']) for a in awards)
    assert len(awards) == n and abs(revenue+result.fun) < 1e-6
    x = np.array([[float(a[k]) for k in ['da','rt','spin','nonspin','up','down']]
                  + [2*float(a['soc'])] for a in awards]).ravel()
    assert np.max(np.abs(np.dot(eq, x)-b)) < 1e-6
    assert np.max(np.dot(rows, x)-rhs) < 1e-6
    assert all(lo-1e-6 <= v <= hi+1e-6 for v, (lo, hi) in zip(x, bounds))
    return dict(hours=n, scipy=-result.fun, rust=revenue,
                median_ns=dict(scipy=statistics.median(times), rust=statistics.median(rust_times)),
                raw_ns=dict(scipy=times, rust=rust_times),
                rust_speedup=statistics.median(times)/statistics.median(rust_times))


def count(x):
    dx = np.diff(x)
    y = x[np.r_[True, dx != 0]]
    dx = dx[dx != 0]
    turns = y[np.r_[True, dx[:-1]*dx[1:] < 0, True]]
    stack, total = [], 0.
    for v in turns.tolist():
        stack.append(v)
        while len(stack) >= 3:
            d = stack[-2]-stack[-3]
            if abs(d) > abs(stack[-1]-stack[-2]):
                break
            if len(stack) == 3:
                total += .5*d*d
                del stack[0]
            else:
                total += d*d
                del stack[-3:-1]
    for a, b in zip(stack, stack[1:]):
        total += .5*(a-b)*(a-b)
    return total


def main():
    dispatch = parity()
    i = np.arange(2**20+1)
    def tri(p):
        return np.minimum(i % p, p-i % p)
    x = (tri(4096)+2*tri(238)+4*tri(30)+8*tri(6))/4096.
    samples = {}
    for name, exe in [('rust','target/release/rain-bench'), ('clang','target/reference')]:
        samples[name] = [(int(t), float(s)) for t, s in
                         (line.split() for line in output(exe).splitlines())]
    samples['python_numpy'] = []
    for run in range(12):
        start = time.perf_counter_ns()
        value = count(x)
        elapsed = time.perf_counter_ns()-start
        if run >= 3:
            samples['python_numpy'].append((elapsed, value))
    assert all(len(s) == 9 and all(t > 0 and v == value for t, v in s)
               for s in samples.values())
    medians = {k: statistics.median(t for t, _ in s) for k, s in samples.items()}
    report = dict(utc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
                  host=platform.platform(), cpu=output('sysctl','-n','machdep.cpu.brand_string')
                  if platform.system() == 'Darwin' else platform.machine(),
                  rustc=output('rustc','-V'), clang=output('clang','--version').splitlines()[0],
                  python=platform.python_version(), numpy=np.__version__, scipy=scipy.__version__,
                  dispatch_lp=dispatch, kernel='rainflow weighted squared depth',
                  samples=len(x), warmups=3, runs=9, median_ns=medians,
                  checksum={k:s[0][1] for k,s in samples.items()},
                  rust_speedup={k:v/medians['rust'] for k,v in medians.items()},
                  raw_ns={k:[t for t,_ in s] for k,s in samples.items()})
    Path('benchmarks/results.json').write_text(json.dumps(report, indent=2)+'\n')
    print(medians, report['rust_speedup'], dispatch)


if __name__ == '__main__':
    main()
