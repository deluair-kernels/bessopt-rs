"""Refresh only the generated measurements in README from the saved run."""
import json
from pathlib import Path

report = json.loads(Path('benchmarks/results.json').read_text())
screen = report['screen']
lp = report['dispatch_lp']
lines = [
    '| Grid | Mean demand MW | Mean VRE MW | Mean net MW | Peak net MW | Peak LST | Largest absolute 1 h net change MW |',
    '|---|---:|---:|---:|---:|---|---:|'
]
datasets = [(Path(p).stem.split('_')[0].upper(), d) for p,d in report['datasets'].items()]
for region, d in datasets:
    lines.append(f"| {region} | {d['demand_mean_mw']:,.1f} | {d['vre_mean_mw']:,.1f} | "
                 f"{d['net_mean_mw']:,.1f} | {d['peak_net_mw']:,.0f} | {d['peak_lst']} | "
                 f"{d['max_abs_ramp_mw']:,.0f} |")
lines.extend(['', 'The following estimates use the observed grid inputs and the assumptions below.', '',
              '| Grid | Forecast RMSE MW | Persistence RMSE MW | 2 h damage | 4 h damage | 8 h damage |',
              '|---|---:|---:|---:|---:|---:|'])
for i, (region, d) in enumerate(datasets):
    fit = d['forecast']
    damage = [screen['engines']['Rust']['values'][24*i+screen['hours'].index(h)] for h in (2,4,8)]
    lines.append(f"| {region} | {fit['rmse_mw']:,.1f} | {fit['persistence_rmse_mw']:,.1f} | "
                 + ' | '.join(f'{v:.3f}' for v in damage)+' |')
lines.extend(['', '### Same-host performance', '',
              f"{report['cpu']}, {report['rustc'].split(' (')[0]}, "
              f"{report['clang'].split(' (')[0]}, Python {report['python']}, "
              f"NumPy {report['numpy']}, SciPy {report['scipy']} and {report['R'] or 'R unavailable'}.",
              '', '| Workload | Engine | Median ms | Engine time / Rust | Checksum | Absolute checksum difference | Max absolute error |',
              '|---|---|---:|---:|---:|---:|---:|'])
for workload, result in [('Duration screen', screen), ('24 h LP', lp)]:
    for engine, r in result['engines'].items():
        lines.append(f"| {workload} | {engine} | {r['median_ms']:.6f} | {r['speedup']:.2f}× | "
                     f"{r['checksum']} | {r['checksum_abs_diff']} | {r['max_abs_diff']} |")
lines.extend(['', f"The ERCOT price scenario returned {lp['perfect']:.4f} units under perfect foresight "
              f"and {lp['mpc']:.4f} with six-hour MPC. The largest constraint violation across the two "
              f"schedules was {max(lp['max_violation']):.3g}."])
path = Path('README.md')
start, end = '<!-- measurements -->', '<!-- /measurements -->'
before, rest = path.read_text().split(start)
_, after = rest.split(end)
path.write_text(before+start+'\n'+'\n'.join(lines)+'\n'+end+after)
