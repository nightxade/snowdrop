// Which journeys a change can affect: the logic behind `npm run journeys -- --changed`.
// The table itself is journeys/areas.json (read it for the rules and how they are applied).
import { execFileSync } from 'node:child_process';
import { readdirSync } from 'node:fs';

/** A glob as a RegExp: `**` crosses `/`, `*` and `?` stay within one path segment. */
export function globToRegExp(glob) {
  let out = '';
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i];
    if (c === '*' && glob[i + 1] === '*') {
      if (glob[i + 2] === '/') {
        out += '(?:.*/)?';
        i += 2;
      } else {
        out += '.*';
        i += 1;
      }
    } else if (c === '*') out += '[^/]*';
    else if (c === '?') out += '[^/]';
    else out += c.replace(/[.+^${}()|[\]\\]/gu, '\\$&');
  }
  return new RegExp(`^${out}$`, 'u');
}

/** The areas that exist: the journey files (journeys/test_composer.py is `composer`). */
export function areasOnDisk(journeysDir) {
  return readdirSync(journeysDir)
    .map((name) => /^test_(.+)\.py$/u.exec(name)?.[1])
    .filter(Boolean)
    .sort();
}

/** The first rule that fits `file`, or undefined. */
export function ruleFor(file, rules) {
  return rules.find((rule) => rule.match.some((glob) => globToRegExp(glob).test(file)));
}

/**
 * What to run for these changed files (paths relative to the project root).
 * `{ all, areas, reasons }`: `all` is the whole fast tier; otherwise `areas` (possibly none: nothing to
 * run). `reasons` says, for every file, what it asked for and why.
 */
export function planRun(files, table) {
  const reasons = [];
  const areas = new Set();
  let all = false;
  for (const file of files) {
    const rule = ruleFor(file, table.rules);
    let run;
    let why;
    if (!rule) {
      run = 'all';
      why = 'no rule for this path (unknown paths run everything)';
    } else if (rule.run === 'self') {
      const area = /^journeys\/test_(.+)\.py$/u.exec(file)?.[1];
      run = area ? [area] : 'all';
      why = rule.why;
    } else {
      run = rule.run;
      why = rule.why;
    }
    reasons.push({ file, run, why });
    if (run === 'all') all = true;
    else if (run !== 'none') for (const a of run) areas.add(a);
  }
  return { all, areas: all ? [] : [...areas].sort(), reasons };
}

/** Rules naming an area that has no journey file (a typo, or a file that was renamed). */
export function unknownAreas(table, known) {
  const names = new Set(known);
  return table.rules.flatMap((rule) =>
    Array.isArray(rule.run) ? rule.run.filter((area) => !names.has(area)) : [],
  );
}

/** The files changed since `ref` (the working tree against it) plus untracked ones, relative to `cwd`. */
export function changedFiles(ref, cwd) {
  const git = (...args) =>
    execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
      .split('\n')
      .filter(Boolean);
  const changed = git('diff', '--name-only', '--relative', '--no-renames', ref, '--', '.');
  const untracked = git('ls-files', '--others', '--exclude-standard');
  return [...new Set([...changed, ...untracked])].sort();
}

/** Prints the plan the way the run reports it. */
export function describePlan(plan, files) {
  const lines = [`--changed: ${files.length} changed file(s)`];
  for (const { file, run, why } of plan.reasons) {
    const what = run === 'all' ? 'everything' : run === 'none' ? 'nothing' : run.join(', ');
    lines.push(`  ${file}: ${what} (${why})`);
  }
  if (plan.all) lines.push('running the whole fast tier');
  else if (plan.areas.length === 0) lines.push('nothing to run: no change touches a journey');
  else lines.push(`running the area(s): ${plan.areas.join(', ')}`);
  return lines.join('\n');
}
