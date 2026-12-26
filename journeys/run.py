#!/usr/bin/env python3
"""
Runs the user journeys (journeys/test_*.py) against a served journey build.

    python3 journeys/run.py --url http://127.0.0.1:4173/ [--full] [name ...]

Without names it runs the fast tier (the commit gate); `--full` adds the journeys marked `slow=True`.
Naming journeys runs exactly those, whatever their tier.

Each journey gets a fresh page load and empty storage (the webview itself is reused, see harness.py). One line per journey; a failure prints the
journeys/ line that failed and saves a screenshot under journeys/shots/.
`--jobs N` (default 4) runs N journeys at once, each worker its own WebKit.

The daemon tier (`--backend daemon`, `@journey(backend='daemon')`, journeys/test_daemon.py) runs the same build against the
real snowdrop-daemon and a fake Signal, and is not part of the default run. Build what it needs first (in the daemon repo,
$SNOWDROP_DAEMON_REPO, default ../snowdrop-daemon):
    cargo build -p snowdrop-daemon --features test-seams --target-dir target/scenario-daemon
    cargo build -p sd-scenario --bin fake-signal
(or point $SNOWDROP_DAEMON_BIN / $SNOWDROP_FAKE_SIGNAL_BIN at the binaries), then `npm run journeys -- --backend daemon`.
It serves the bundle itself (journeys/forwarder.py, one per worker) instead of using `--url`; see journeys/daemon_world.py.
Exit status is non-zero if any journey failed.
"""
import argparse
import contextlib
import importlib.util
import itertools
import json
import os
import random
import selectors
import signal
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE))

import harness  # noqa: E402


def load_journeys():
    """Every journey, each marked with the file it is in (`file`) and its area (the file's name without `test_`)."""
    for path in sorted(HERE.glob('test_*.py')):
        before = len(harness.JOURNEYS)
        spec = importlib.util.spec_from_file_location(path.stem, path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        for entry in harness.JOURNEYS[before:]:
            entry['file'] = path.name
            entry['area'] = path.stem[len('test_'):]
    return harness.JOURNEYS


def areas_of(journeys):
    return sorted({j['area'] for j in journeys})


def choose_areas(journeys, areas, files):
    """The set of areas named by `--area` (repeatable, or comma separated) and `--file test_x.py`, or an error message."""
    known = areas_of(journeys)
    chosen, unknown = set(), []
    for value in areas or []:
        for name in (part.strip() for part in value.split(',') if part.strip()):
            (chosen.add(name) if name in known else unknown.append(name))
    for value in files or []:
        for name in (part.strip() for part in value.split(',') if part.strip()):
            area = name[len('test_'):-len('.py')] if name.startswith('test_') and name.endswith('.py') else name
            (chosen.add(area) if area in known else unknown.append(name))
    if unknown:
        return None, f'unknown area(s): {", ".join(unknown)}; the areas are: {", ".join(known)}'
    return chosen, None


def failing_line(exc):
    """The journey-file line (and its source) the failure came from."""
    for frame in reversed(traceback.extract_tb(exc.__traceback__)):
        if Path(frame.filename).name.startswith('test_'):
            return f'{Path(frame.filename).name}:{frame.lineno}: {frame.line}'
    return 'unknown step'


def is_the_known_failure(entry, exc, where):
    """A known-bug journey fails the way it is known to: an expectation that does not hold,
    at the step it names. A script error, a missing element, a page error or a timeout
    anywhere else is a different failure and counts as one."""
    return isinstance(exc, harness.ExpectationFailed) and entry['fails_at'] in where


def run_one(entry, base_url, shots, phases=None):
    """Runs one journey on a fresh page load; returns its failure, or None. `phases`, if given, is filled with
    where the time went (see harness.Page.phases)."""
    daemon = entry.get('backend') == 'daemon'
    world = None
    t_world = time.monotonic()
    settings = entry.get('settings')
    if daemon:
        import daemon_world

        settings = harness._merged(settings or {}, {'connection': {'backend': 'signal-cli', 'daemonUrl': '/signal-cli'}})
        try:
            world = daemon_world.World(entry.get('receive', 'on-connection'), entry.get('linked', True))
        except daemon_world.WorldError as exc:
            return (failing_line(exc), str(exc), exc, None)
        base_url = world.url
    page = harness.Page(base_url, entry['query'], settings, entry.get('notifications', False), entry.get('microphone'), daemon)
    if phases is not None and daemon:
        phases['world'] = time.monotonic() - t_world
    failure = None
    try:
        if entry.get('open_page', True):
            page.open()
        if daemon:
            entry['fn'](page, world)
            missing = page.eval('window.__unimplemented')
            if missing:
                print(f'      note: {entry["name"]}: the daemon does not implement {", ".join(missing)} yet; the harness answered it empty', flush=True)
        else:
            entry['fn'](page)
        errors = page.page_errors()
        if errors:
            raise harness.JourneyFailure(f'the page reported errors: {errors[:3]}')
    except Exception as exc:  # noqa: BLE001 - every failure is a failed journey
        failure = (failing_line(exc), str(exc) or exc.__class__.__name__, exc)
        shots.mkdir(parents=True, exist_ok=True)
        shot = shots / f'{entry["name"]}.png'
        failure += (shot if page.shot(shot) else None,)
        try:
            happened = page.eval('window.__inputLog')
        except harness.JourneyFailure:
            happened = []
        if happened:
            failure = failure[:1] + (failure[1] + '\n      input: ' + '\n             '.join(happened),) + failure[2:]
        if world is not None:
            tail = world.log_tail()
            try:
                refused = page.eval('window.__rpcErrors')
            except harness.JourneyFailure:
                refused = []
            extra = (f'\n      daemon log: {tail}' if tail else '') + (f'\n      rpc errors: {refused[-5:]}' if refused else '')
            failure = failure[:1] + (failure[1] + extra,) + failure[2:]
    finally:
        page.close()
        if world is not None:
            world.stop()
        if phases is not None:
            phases.update(page.phases)
    return failure


def timed(entry, base_url, shots):
    t0 = time.monotonic()
    phases = {}
    before = dict(harness.SPENT)
    failure = run_one(entry, base_url, shots, phases)
    took = time.monotonic() - t0
    phases['body'] = max(0.0, took - sum(phases.values()))
    for kind, seconds in harness.SPENT.items():
        phases['body_' + kind] = seconds - before[kind]
    return failure, took, phases


def outcome(entry, failure, took, phases=None):
    """(name, 'pass' | 'fail' | 'known', seconds, the lines to print, phases) for one journey run."""
    name, kind, lines = _outcome(entry, failure, took)
    return name, kind, took, lines, phases or {}


def _outcome(entry, failure, took):
    name, known = entry['name'], entry['known_bug']
    if failure is None and known is None:
        return name, 'pass', [f'PASS  {name}  ({took:.1f}s)']
    if failure is None:
        return name, 'fail', [f'FAIL  {name}  ({took:.1f}s)', f'      it passes now: remove its known_bug marker ({known})']
    where, why, exc, shot = failure
    if known is not None and is_the_known_failure(entry, exc, where):
        return name, 'known', [f'KNOWN {name}  ({took:.1f}s)  {known}', f'      still failing at {where}']
    lines = [f'FAIL  {name}  ({took:.1f}s)']
    if known is not None:
        lines += [f'      a known bug ({known}), but not failing the way it is known to:',
                  f'      expected an expectation failing at a line with {entry["fails_at"]!r}']
    lines += [f'      at {where}', f'      {why}']
    if shot:
        lines.append(f'      screenshot: {shot}')
    return name, 'fail', lines


# ---------------------------------------------------------------- parallel runs

TIMINGS = HERE / 'shots' / 'timings.json'
RESULT = '@@journey-result '


def remember_timings(took_by_name):
    """Keeps how long each journey took, so the next parallel run starts the slow ones first."""
    try:
        known = json.loads(TIMINGS.read_text()) if TIMINGS.exists() else {}
        known.update({name: round(took, 1) for name, took in took_by_name.items()})
        current = {entry['name'] for entry in harness.JOURNEYS}
        known = {name: took for name, took in known.items() if name in current}  # a removed journey's time goes too
        TIMINGS.parent.mkdir(parents=True, exist_ok=True)
        TIMINGS.write_text(json.dumps(known, indent=1, sort_keys=True))
    except (OSError, ValueError):
        pass


def slowest_first(selected):
    try:
        known = json.loads(TIMINGS.read_text())
    except (OSError, ValueError):
        known = {}
    return sorted(selected, key=lambda entry: -known.get(entry['name'], 5.0))


# Per worker, for `--timing`: when it started (the run's clock), when its first journey began, when it ran out of work.
WORKER_TIMES = []


@contextlib.contextmanager
def broadway():
    """A GTK display of its own for the onscreen journeys, shown nowhere: yields the environment that opens windows on it."""
    display = f':{os.getpid()}'
    with tempfile.TemporaryDirectory(prefix='journeys-broadway-') as folder:
        env = {**os.environ, 'XDG_RUNTIME_DIR': folder, 'GDK_BACKEND': 'broadway', 'BROADWAY_DISPLAY': display, 'JOURNEY_ONSCREEN': '1'}
        server = subprocess.Popen(
            ['broadwayd', '--unixsocket', f'{folder}/http', display],
            env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        try:
            deadline = time.monotonic() + 10
            # An abstract socket: no file, only this list has it.
            while f'{folder}/broadway' not in Path('/proc/net/unix').read_text():
                if server.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError('broadwayd did not start (the onscreen journeys need it)')
                time.sleep(0.02)
            yield env
        finally:
            server.terminate()
            server.wait()


def run_onscreen(selected, base_url, keep_order=False):
    with broadway() as env:
        yield from run_parallel(selected, base_url, min(2, len(selected)), keep_order, env)


def run_parallel(selected, base_url, jobs, keep_order=False, env=None):
    """`jobs` worker processes (each its own WebKit, pages ephemeral as always) take journeys from one
    queue, slowest first (or in the order given, with `keep_order`); results are yielded as they finish."""
    queue = [entry['name'] for entry in (selected if keep_order else slowest_first(selected))]
    workers = []
    run_start = time.monotonic()
    times = {}
    for _ in range(jobs):
        proc = subprocess.Popen(
            [sys.executable, str(Path(__file__).resolve()), *(['--url', base_url] if base_url else []), '--worker'],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env,
        )
        workers.append(proc)
        times[proc] = {'journeys': 0}
        WORKER_TIMES.append(times[proc])
    busy = {}
    selector = selectors.DefaultSelector()

    def hand_out(proc):
        if queue:
            busy[proc] = queue.pop(0)
            proc.stdin.write(busy[proc] + '\n')
            proc.stdin.flush()
        else:
            busy.pop(proc, None)
            times[proc]['out_of_work'] = time.monotonic() - run_start
            proc.stdin.close()
            selector.unregister(proc.stdout)

    for proc in workers:
        selector.register(proc.stdout, selectors.EVENT_READ, proc)
        hand_out(proc)
    pending = {proc: b'' for proc in workers}
    try:
        while busy:
            for key, _ in selector.select():
                proc = key.data
                chunk = os.read(proc.stdout.fileno(), 65536)
                if not chunk:
                    name = busy.pop(proc, None)
                    selector.unregister(proc.stdout)
                    if name:
                        yield name, 'fail', 0.0, [f'FAIL  {name}', '      the worker running it exited'], {}
                    continue
                *lines, pending[proc] = (pending[proc] + chunk).split(b'\n')
                for raw in lines:
                    line = raw.decode()
                    if line.startswith(RESULT):
                        result = tuple(json.loads(line[len(RESULT):]))
                        times[proc]['journeys'] += 1
                        times[proc].setdefault('first_began', time.monotonic() - run_start - result[2])
                        times[proc]['last_ended'] = time.monotonic() - run_start
                        yield result
                        hand_out(proc)
                    else:
                        print(line, flush=True)
    finally:
        for proc in workers:
            if proc.stdin and not proc.stdin.closed:
                proc.stdin.close()
            proc.wait()


def worker(base_url):
    """`--worker`: runs the journeys named on stdin, one per line, and reports each on stdout."""
    by_name = {entry['name']: entry for entry in load_journeys()}
    shots = HERE / 'shots'
    for line in sys.stdin:
        entry = by_name[line.strip()]
        result = outcome(entry, *timed(entry, base_url, shots))
        print(RESULT + json.dumps(result), flush=True)
    return 0



def print_timing(total, took_by_name, phases_by_name):
    """`--timing`: the run's time by phase (summed over journeys), per worker, and the slowest 30 journeys."""
    names = ('init', 'load', 'ready', 'body', 'close')
    sums = {n: sum(p.get(n, 0.0) for p in phases_by_name.values()) for n in names}
    count = max(1, len(took_by_name))
    print(f'timing: {len(took_by_name)} journeys, {sum(took_by_name.values()):.0f}s of journey time in {total:.1f}s of wall time', flush=True)
    print('  per journey (mean): ' + ', '.join(f'{n} {sums[n] / count:.2f}s' for n in names), flush=True)
    print('  total: ' + ', '.join(f'{n} {sums[n]:.0f}s' for n in names), flush=True)
    spent = {k: sum(p.get('body_' + k, 0.0) for p in phases_by_name.values()) for k in harness.SPENT}
    print('  of all journey time: ' + ', '.join(f'{k} {v:.0f}s' for k, v in spent.items())
          + ' (pause: fixed pumps in input steps; poll: wait_for / expect_stays polling pauses; script: time in page scripts, incl. waits on the page)', flush=True)
    for i, w in enumerate(WORKER_TIMES):
        began, ended, out = w.get('first_began', 0.0), w.get('last_ended', 0.0), w.get('out_of_work', 0.0)
        print(f'  worker {i}: {w["journeys"]} journeys, first began at {began:.1f}s (startup), last ended at {ended:.1f}s, tail idle {total - ended:.1f}s', flush=True)
    for name, took in sorted(took_by_name.items(), key=lambda item: -item[1])[:30]:
        p = phases_by_name.get(name, {})
        print(f'  {took:5.1f}s  {name}  ({", ".join(f"{n} {p.get(n, 0.0):.1f}" for n in names)})', flush=True)


def run_fuzz(args):
    """`--fuzz`: seeded random walks, one fresh page load per seed. Every seed runs, even after one fails;
    each failure is printed with its replay command. Returns 1 if any seed failed."""
    import fuzz

    seeds = list(args.seed or [])
    if args.seeds:
        try:
            low, high = (int(part) for part in args.seeds.split('-'))
        except ValueError:
            low = high = None
        if low is None or low > high:
            print(f'--seeds expects a range A-B with A <= B (for example 8-12), got {args.seeds!r}')
            return 2
        seeds += range(low, high + 1)
    if not seeds:
        seeds = [1]
    shots = HERE / 'shots'
    failed = 0
    for seed in seeds:
        t0 = time.monotonic()
        skipped = []
        try:
            mode = fuzz.mode_for(args.mode, seed)
        except ValueError as e:
            print(e)
            return 2
        entry = {
            'name': f'fuzz_seed_{seed}',
            'query': 'journeyCatchUp=held',
            'settings': fuzz.MODES[mode],
            'fn': lambda page, s=seed, m=mode: skipped.append(fuzz.fuzz(page, s, args.steps, m)),
        }
        failure = run_one(entry, args.url, shots)
        took = time.monotonic() - t0
        if failure is None:
            print(f'PASS  fuzz seed {seed}, {args.steps} steps, mode {mode}  ({took:.1f}s)', flush=True)
            if skipped:
                done = skipped[0]
                print(f'      skipped actions: {sum(done["skips"].values())}', flush=True)
                print('      ran: ' + ', '.join(f'{k} {v}' for k, v in sorted(done['walked'].items())), flush=True)
            continue
        failed += 1
        _where, why, _exc, shot = failure
        print(f'FAIL  fuzz seed {seed}, {args.steps} steps, mode {mode}  ({took:.1f}s)', flush=True)
        print(f'      {why}')
        if shot:
            print(f'      screenshot: {shot}')
    print(f'{len(seeds) - failed} of {len(seeds)} seeds passed', flush=True)
    return 1 if failed else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--url', help='the served journey build (the mock tier; the daemon tier starts its own previews)')
    ap.add_argument('names', nargs='*')
    ap.add_argument('--backend', choices=('mock', 'daemon'), default='mock',
                    help='mock (default): the journeys on the built-in mock backend, the commit gate. daemon: the journeys '
                         'marked backend="daemon", on the real snowdrop-daemon against fake-signal (journeys/daemon_world.py; '
                         'needs the two daemon binaries built, see its docstring). Names given on the command line run as they are marked.')
    ap.add_argument('--fuzz', action='store_true', help='run the random walk (journeys/fuzz.py) instead of the journeys')
    ap.add_argument('--seed', type=int, action='append', help='fuzz: a seed (repeat for several); with --shuffle: the order\'s seed')
    ap.add_argument('--shuffle', action='store_true', help='run the journeys in a random order (not slowest first), to show none depends on the one before it; prints its seed')
    ap.add_argument('--seeds', help='fuzz: a range of seeds, A-B (inclusive)')
    ap.add_argument('--mode', default='standard', help='fuzz: standard, vim, tui, theme, or seed (one of them by the seed)')
    ap.add_argument('--steps', type=int, default=300, help='fuzz: steps per seed (default 300)')
    ap.add_argument('--jobs', type=int, default=int(os.environ.get('JOURNEY_JOBS', '4')),
                    help='journeys run at once, each in its own WebKit (default 4, or $JOURNEY_JOBS; 1 runs them in turn)')
    ap.add_argument('--full', action='store_true', help='also run the slow tier (journeys marked slow=True)')
    ap.add_argument('--area', action='append', help='only the journeys of this area (a journey file: test_composer.py is `composer`); repeatable or comma separated')
    ap.add_argument('--file', action='append', help='only the journeys in this file (test_composer.py); repeatable or comma separated')
    ap.add_argument('--timing', action='store_true', help='print where the time went: per phase, per worker, the slowest 30')
    ap.add_argument('--worker', action='store_true', help=argparse.SUPPRESS)
    args = ap.parse_args()

    harness.require_display()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))  # runs the cleanup that stops the daemon tier's children
    if args.worker:
        return worker(args.url)
    if args.backend == 'mock' and not args.url:
        print('--url is required for the mock backend')
        return 2
    if args.fuzz:
        if args.names:
            print(f'--fuzz runs random walks, not journeys; journey names were given: {", ".join(args.names)}')
            return 2
        return run_fuzz(args)
    journeys = load_journeys()
    known = {j['name'] for j in journeys}
    unknown = [n for n in args.names if n not in known]
    if unknown:
        print(f'unknown journey(s): {", ".join(unknown)}; known: {", ".join(sorted(known))}')
        return 2
    areas, problem = choose_areas(journeys, args.area, args.file)
    if problem:
        print(problem)
        return 2
    if args.names and areas:
        print('give journey names, or --area / --file, not both')
        return 2
    if args.names:
        selected = [j for j in journeys if j['name'] in args.names]
        skipped = 0
    else:
        in_scope = [j for j in journeys if j['backend'] == args.backend and (not areas or j['area'] in areas)]
        selected = [j for j in in_scope if args.full or not j['slow']]
        skipped = len(in_scope) - len(selected)
        if areas:
            print(f'running {len(selected)} journeys of the area(s): {", ".join(sorted(areas))}', flush=True)

    if args.shuffle:
        seed = args.seed[-1] if args.seed else random.SystemRandom().randrange(1, 10**6)
        selected = list(selected)
        random.Random(seed).shuffle(selected)
        print(f'shuffled: the journeys run in a random order, seed {seed} (repeat it with --shuffle --seed {seed})', flush=True)

    shots = HERE / 'shots'
    started = time.monotonic()
    WORKER_TIMES.clear()
    onscreen = [j for j in selected if j['onscreen']]
    offscreen = [j for j in selected if not j['onscreen']]
    jobs = max(1, min(args.jobs, len(offscreen)))
    if jobs > 1:
        results = run_parallel(offscreen, args.url, jobs, keep_order=args.shuffle)
    else:
        results = (outcome(entry, *timed(entry, args.url, shots)) for entry in offscreen)
    if onscreen:
        results = itertools.chain(results, run_onscreen(onscreen, args.url, keep_order=args.shuffle))
    failed = still_known = 0
    took_by_name = {}
    phases_by_name = {}
    for name, kind, took, lines, phases in results:
        took_by_name[name] = took
        phases_by_name[name] = phases
        failed += kind == 'fail'
        still_known += kind == 'known'
        print('\n'.join(lines), flush=True)
    total = time.monotonic() - started
    remember_timings(took_by_name)
    passed = len(selected) - failed - still_known
    slowest = sorted(took_by_name.items(), key=lambda item: -item[1])[:5]
    if len(took_by_name) > 5:
        print('slowest: ' + ', '.join(f'{name} {took:.1f}s' for name, took in slowest), flush=True)
    tier = f' ({skipped} slow journeys not run: --full runs them)' if skipped else ''
    if args.timing:
        print_timing(total, took_by_name, phases_by_name)
    print(f'{passed} passed, {failed} failed, {still_known} known bugs in {total:.1f}s{tier}', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
