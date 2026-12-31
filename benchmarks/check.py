"""Empirical storage duration screen, net load diagnostics and independent LP."""
import csv
import datetime
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
import warnings
from statsmodels.tools.sm_exceptions import SingularMatrixWarning

import numpy as np
import scipy
from scipy.optimize import linprog
import statsmodels.api as sm

FILES = [Path(f'data/{region}_hourly_2025.csv') for region in ('ercot', 'pjm')]
CLI = 'target/release/bessopt'
TOL = 1e-10


def output(*cmd, **kw):
    return subprocess.check_output(cmd, text=True, **kw).strip()


def samples(lines):
    return [(int(t), np.array(v, dtype=float))
            for t, *v in map(str.split, lines.splitlines())]


def timed(fn):
    runs = []
    for i in range(12):
        start = time.perf_counter_ns()
        v = fn()
        elapsed = time.perf_counter_ns()-start
        if i >= 3:
            runs.append((elapsed, np.atleast_1d(v)))
    return runs


def summary(runs, size):
    base = runs['Rust'][0][1]
    rows = {}
    for name, data in runs.items():
        assert len(data) == 9
        assert all(t > 0 and v.shape == (size,) and np.isfinite(v).all() for t, v in data)
        times = [t for t, _ in data]
        err = max(float(np.max(abs(v-base))) for _, v in data)
        # Mean avoids amplification of floating-point noise in long sums.
        checksum = float(data[0][1].mean())
        diff = max(abs(float(v.mean()-base.mean())) for _, v in data)
        assert max(diff, err) <= TOL, (name, diff, err)
        rows[name] = dict(raw_ns=times, median_ms=statistics.median(times)/1e6,
                          checksum=checksum, checksum_abs_diff=diff, max_abs_diff=err,
                          values=data[0][1].tolist())
    for row in rows.values():
        row['speedup'] = row['median_ms']/rows['Rust']['median_ms']
    return rows


def screen(x):
    # NumPy groups equal signs. Advance all durations together.
    x = x[x != 0]
    runs = np.add.reduceat(x, np.r_[0, 1+np.flatnonzero(np.diff(np.signbit(x)))])
    delta = runs[:, None] / np.arange(1, 13, .5)
    states = np.empty((len(runs)+1, 24))
    states[0] = .5
    for i, row in enumerate(delta):
        np.clip(states[i]+row, 0., 1., out=states[i+1])
    return [count(path) for path in states.T.tolist()]


def count(turns):
    stack, total = [], 0.
    for v in turns:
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


def check_forecast(path, net, wind, solar):
    fit = json.loads(output(CLI, 'forecast', path, '7008'))
    i = np.arange(168, 7008)
    x = np.column_stack([np.ones(len(i)), net[i-1]/1000, net[i-24]/1000,
                         net[i-168]/1000, wind[i-24]/1000, solar[i-24]/1000,
                         (wind[i-24]+solar[i-24])/1000])
    with warnings.catch_warnings():
        warnings.simplefilter('ignore', SingularMatrixWarning)
        model = sm.OLS(net[i]/1000, x).fit()
    assert model.model.rank == fit['rank'] == 6
    errors = {'beta': float(max(abs(fit['coefficients']-model.params)))}
    for kind in ['HC0', 'HC1', 'HC2', 'HC3', 'HAC24']:
        ref = (model.get_robustcov_results(cov_type='HAC', maxlags=24, use_correction=False)
               if kind == 'HAC24' else model.get_robustcov_results(cov_type=kind))
        errors[kind] = float(max(abs(fit['se'][kind]-ref.bse)))
    # statsmodels' cluster correction counts columns rather than effective rank.
    b = np.linalg.pinv(x)
    days = len(i)//24
    sums = np.zeros((3, 7))
    for sl in np.split(np.arange(len(i)), days):
        ev, q = np.linalg.eigh(np.eye(24)-x[sl]@b[:, sl])
        for j in range(3):
            sums[j] += (b[:, sl]@q@((q.T@model.resid[sl])*ev**(-.5*j)))**2
    sums[0] *= days/(days-1)*(len(i)-1)/(len(i)-6)
    sums[2] *= (days-1)/days
    for j, se in enumerate(np.sqrt(sums), 1):
        errors[f'CRV{j}'] = float(max(abs(fit['se'][f'CRV{j}']-se)))
    # Verify the seeded Rademacher draws and sample SD independently.
    mask = (1 << 64)-1
    state = 0x5eed1234
    signs = np.empty((999, days))
    for row in signs:
        for g in range(days):
            state ^= (state << 13) & mask
            state ^= state >> 7
            state ^= (state << 17) & mask
            row[g] = 1 if state >> 63 == 0 else -1
    scores = (b*model.resid).reshape(7, days, 24).sum(axis=2)
    bootstrap = (signs@scores.T).std(axis=0, ddof=1)
    errors['wild999'] = float(max(abs(fit['se']['wild999']-bootstrap)))
    assert max(errors.values()) <= TOL, errors
    fit['reference_max_abs_diff'] = errors
    return fit


def empirical(path):
    sha = hashlib.sha256(path.read_bytes()).hexdigest()
    assert sha in Path('data/MANIFEST.md').read_text()
    with path.open() as f:
        rows = list(csv.DictReader(f))
    assert len(rows) == 8760 and len(rows[0]) == 6
    for i, row in enumerate(rows):
        stamp = datetime.datetime(2025, 1, 1)+datetime.timedelta(hours=i)
        assert int(row['hour_idx']) == i and row['lst_timestamp'] == stamp.strftime('%Y-%m-%d %H:%M')
    demand, wind, solar, vre = np.loadtxt(path, delimiter=',', skiprows=1, usecols=(2,3,4,5)).T
    net = demand-vre
    assert np.max(abs(wind+solar-vre)) <= TOL
    req = []
    for day in net.reshape(-1, 24):
        ac = np.clip((sum(day)/24-day)/5000, -1, 1)
        req.extend(np.where(ac > 0, ac*.95, ac/.95))
    stats = dict(sha256=sha, rows=len(net), demand_mean_mw=demand.mean(),
                 vre_mean_mw=vre.mean(), net_mean_mw=net.mean(), peak_net_mw=net.max(),
                 peak_lst=rows[net.argmax()]['lst_timestamp'],
                 max_abs_ramp_mw=abs(np.diff(net)).max(),
                 forecast=check_forecast(path, net, wind, solar))
    return stats, req, net


def linear_program(data):
    # Signed DA, RT and four service quantities, plus stored energy in MWh.
    n = len(data)
    rows, rhs, eq, b, bounds, profit = [], [], [], [], [], []
    eye = np.eye(7*n)
    for i, params in enumerate(data):
        da, rt, _, _, c0, c1, c2, c3 = params[:8]
        d, r, s, ns, u, dn, end = eye[7*i:7*i+7]
        start = eye[7*i-1] if i else np.zeros_like(d)
        init = 1 if i == 0 else 0
        rows.extend([d+r+s+ns+u, -d-r+dn])
        rhs.extend([1, 1])
        for state, k in [(start, init), (start-.2*(d+r+u), init),
                         (start-.3*(d+r)-.2*u+.1*dn, init), (end, 0)]:
            rows.extend([.25*s+.5*ns+.75*u-state, .5*dn+state])
            rhs.extend([k, 2-k])
        eq.append(end-start+d+r+.2*u-.1*dn)
        b.append(init)
        bounds.extend([(-1, 1)]*2 + [(0, v) for v in params[8:12]] +
                      ([(1, 1)] if i == n-1 else [(0, 2)]))
        profit.extend([da, rt, c0, c1, c2+6+.2*rt, c3+2-.1*rt, 0])
    result = linprog(-np.array(profit), rows, rhs, eq, b, bounds, method='highs',
                     options={'primal_feasibility_tolerance': TOL,
                              'dual_feasibility_tolerance': TOL})
    assert result.success
    return -result.fun, rows, rhs, eq, b, bounds


def dispatch(net):
    day = int(np.argmax(net))//24*24
    # Scenario prices only. DA follows yesterday's net GW, RT today's.
    data = [[net[t-24]/1000, net[t]/1000, 0, 0, 3, 2, 4, 5,
             .4, .5, .6, .7, .25, .5, .75, .5, 2, 1, 3, 2, .2, .1, 298.15]
            for t in range(day, day+24)]
    value, rows, rhs, eq, b, bounds = linear_program(data)
    with tempfile.TemporaryDirectory() as folder:
        paths = [Path(folder)/name for name in ['plant', 'curve', 'market.json']]
        paths[0].write_text('2,1,1,0.5,298.15,0.5,0,0,2,8,0,0,0,0,0,1')
        paths[1].write_text('0.5,1,1')
        paths[2].write_text(json.dumps(data))
        rust = samples(output('target/release/dispatch-bench', paths[2]))
        runs = summary({'Rust': rust, 'SciPy': timed(lambda: linear_program(data)[0])}, 1)
        awards = list(csv.DictReader(io.StringIO(output(CLI, *paths))))
        for i in range(24):
            forecast = [row.copy() for row in data[i:i+6]]
            for row in forecast:
                row[1] = row[0]
            np.savetxt(Path(folder)/f'{i}.csv', forecast, delimiter=',')
        mpc = list(csv.DictReader(io.StringIO(output(CLI, *paths, folder))))
    revenue = sum(float(a['revenue']) for a in awards)
    assert len(awards) == len(mpc) == 24 and abs(revenue-value) <= TOL
    residuals = []
    for report in (awards, mpc):
        x = np.array([[float(a[k]) for k in ['da','rt','spin','nonspin','up','down']]
                      + [2*float(a['soc'])] for a in report]).ravel()
        err = max(np.max(abs(eq@x-b)), np.max(rows@x-rhs),
                  max(max(lo-v, v-hi) for v, (lo, hi) in zip(x, bounds)))
        assert err <= TOL
        residuals.append(float(err))
    return dict(start_hour=day, hours=24, engines=runs, max_violation=residuals,
                perfect=revenue, mpc=sum(float(a['revenue']) for a in mpc))


def signal_example():
    args = ['examples/'+p for p in ['plant.csv','curve.csv','market.csv','signal.json']]
    result = subprocess.run([CLI, *args], text=True, capture_output=True, check=True)
    rows = list(csv.DictReader(io.StringIO(result.stdout)))
    stats = {k: float(v) for k, v in (item.split('=') for item in result.stderr.split())}
    assert len(rows) == 2 and abs(float(rows[-1]['soc'])-.5) < 1e-7
    assert stats['rainflow_cuts'] > 0 and stats['peak_kelvin'] > 298.15
    assert 0 < stats['net'] < stats['revenue']
    assert stats['cycle_fade'] > 0 and stats['calendar_fade'] > 0
    return stats


def main():
    info, requests, net = zip(*(empirical(path) for path in FILES))
    requests = np.array(requests)
    binary = Path('target/requests.bin')
    requests.tofile(binary)
    with binary.open('rb') as f:
        runs = {'Rust': samples(output('target/release/rain-bench', *FILES, stdin=f))}
    with binary.open('rb') as f:
        runs['Clang'] = samples(output('target/reference', stdin=f))
    runs['Python/NumPy'] = timed(lambda: np.concatenate([screen(x) for x in requests]))
    if shutil.which('Rscript'):
        runs['R'] = samples(output('Rscript', '--vanilla', 'benchmarks/reference.R', binary))
    engines = summary(runs, 48)
    report = dict(utc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
                  host=platform.platform(), logical_cpus=os.cpu_count(),
                  cpu=output('sysctl','-n','machdep.cpu.brand_string')
                  if platform.system() == 'Darwin' else platform.machine(),
                  rustc=output('rustc','-V'), clang=output('clang','--version').splitlines()[0],
                  flags='-O3 -mcpu=native', rustflags=os.environ.get('RUSTFLAGS','').strip(),
                  release_profile='opt-level=3, lto=fat, codegen-units=1',
                  highs=output('cargo','tree','--locked','-p','highs-sys','--depth','0').splitlines()[0],
                  python=platform.python_version(),
                  numpy=np.__version__, scipy=scipy.__version__, statsmodels=sm.__version__,
                  R=output('Rscript','--version') if 'R' in engines else None,
                  datasets=dict(zip(map(str, FILES), info)),
                  warmups=3, runs=9, tolerance=TOL,
                  screen=dict(region_duration_hours=requests.size*24, mw=5000, efficiency=.95,
                              hours=np.arange(1.,13.,.5).tolist(), engines=engines,
                              request_sha256=hashlib.sha256(binary.read_bytes()).hexdigest()),
                  dispatch_lp=dispatch(net[0]), signal_example=signal_example())
    Path('benchmarks/results.json').write_text(json.dumps(report, indent=2, allow_nan=False)+'\n')
    for bench in ('screen','dispatch_lp'):
        for name, row in report[bench]['engines'].items():
            print(bench, name, row['median_ms'],row['speedup'],row['max_abs_diff'])


if __name__ == '__main__':
    main()
