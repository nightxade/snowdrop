import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, it } from 'vitest';
import { write } from './golden';

const versionOf = (name: string): string => {
  const about = readFileSync(resolve('node_modules', name, 'package.json'), 'utf8');
  return (JSON.parse(about) as { version: string }).version;
};

/** Not crates. What was taken from a package of the web app has that package's version. */
const OTHERS = [
  ['Emojibase', versionOf('emojibase-data'), 'MIT', 'https://emojibase.dev'],
  ['GStreamer', '1', 'LGPL-2.1-or-later', 'https://gstreamer.freedesktop.org'],
  ['GTK', '4', 'LGPL-2.1-or-later', 'https://www.gtk.org'],
  [
    'Inter',
    versionOf('@fontsource-variable/inter'),
    'OFL-1.1',
    'https://fontsource.org/fonts/inter',
  ],
  [
    'JetBrains Mono',
    versionOf('@fontsource-variable/jetbrains-mono'),
    'OFL-1.1',
    'https://fontsource.org/fonts/jetbrains-mono',
  ],
  ['Lucide', versionOf('lucide-react'), 'ISC', 'https://lucide.dev'],
];

const ALLOWED = new Set([
  ...['MIT', 'ISC', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', 'OFL-1.1', 'Unicode-3.0'],
  ...['CC0-1.0', 'MPL-2.0', 'LGPL-2.1-or-later'],
]);

/** One choice of an "or" is enough, and of an "and" each part counts. */
const isAllowed = (licence: string): boolean =>
  licence
    .replaceAll(/[()]/gu, '')
    .split(' AND ')
    .every((part) => part.split(' OR ').some((one) => ALLOWED.has(one)));

interface Metadata {
  workspace_members: string[];
  packages: {
    id: string;
    name: string;
    version: string;
    license: string | null;
    repository: string | null;
  }[];
  resolve: {
    nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[];
  };
}

/** The crates that ours use themselves, but for those of tests. */
it('writes down what the native app is built on', () => {
  const linux = ['--filter-platform', 'x86_64-unknown-linux-gnu'];
  const answer = execFileSync(
    'cargo',
    ['metadata', '--format-version', '1', '--locked', ...linux],
    {
      cwd: resolve('native'),
      encoding: 'utf8',
      maxBuffer: 1 << 28,
    },
  );
  const { workspace_members, packages, resolve: graph } = JSON.parse(answer) as Metadata;
  const own = new Set(workspace_members);
  const used = new Set(
    graph.nodes
      .filter((node) => own.has(node.id))
      .flatMap((node) => node.deps)
      .filter((dep) => !own.has(dep.pkg) && dep.dep_kinds.some(({ kind }) => kind === null))
      .map((dep) => dep.pkg),
  );
  const crates = packages
    .filter(({ id }) => used.has(id))
    .map(({ name, version, license, repository }) => [
      name,
      version,
      license ?? '',
      (repository ?? `https://crates.io/crates/${name}`).replace(/(\.git|\/)$/u, ''),
    ]);
  const all = [...crates, ...OTHERS].sort(([a = ''], [b = '']) =>
    a.toLowerCase() < b.toLowerCase() ? -1 : 1,
  );
  for (const [name, , licence = ''] of all)
    expect(isAllowed(licence), `${name}: ${licence}`).toBe(true);
  const lines = all.map((one) => one.join('\t')).join('\n');
  write(resolve('native/crates/view/src/settings/licences.tsv'), `${lines}\n`);
});
