import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

/** A repeatable random source (mulberry32): the golden files must not change from run to run. */
export class Random {
  constructor(private state: number) {}

  next(): number {
    this.state = (this.state + 0x6d2b79f5) | 0;
    let t = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  }

  /** A whole number from `min` up to and including `max`. */
  int(min: number, max: number): number {
    return min + Math.floor(this.next() * (max - min + 1));
  }

  chance(p: number): boolean {
    return this.next() < p;
  }

  pick<T>(items: readonly T[]): T {
    return items[this.int(0, items.length - 1)] as T;
  }

  /** `min` to `max` things made by `make`. */
  list<T>(min: number, max: number, make: () => T): T[] {
    return Array.from({ length: this.int(min, max) }, make);
  }
}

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
