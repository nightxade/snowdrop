import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

export { Random } from './random';

/** Writes a file, unless it is that already: what is built from it is not built again then. */
export function write(file: string, text: string): void {
  if (existsSync(file) && readFileSync(file, 'utf8') === text) return;
  writeFileSync(file, text);
}

/** Writes `crates/<crate>/tests/golden/<name>.json`: one `{ input, output }` per line. */
export function golden<I>(
  crate: string,
  name: string,
  inputs: readonly I[],
  answer: (input: I) => unknown,
): void {
  // Not from `import.meta.url`: a test with a made-up browser has a made-up URL.
  const file = resolve(`native/crates/${crate}/tests/golden/${name}.json`);
  mkdirSync(dirname(file), { recursive: true });
  const rows = inputs.map((input) => {
    // Before asking: the answer must not depend on a function changing its input.
    const asked = JSON.stringify(input);
    const output = answer(input);
    return `{"input":${asked},"output":${JSON.stringify(output ?? null)}}`;
  });
  write(file, `[\n${rows.join(',\n')}\n]\n`);
}
