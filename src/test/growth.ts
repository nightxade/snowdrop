import { readFileSync } from 'node:fs';

/**
 * How long the processor worked on this thread, in ms: neither what others interrupt it with nor
 * the garbage collector beside it counts. From Linux, as Node 22 cannot tell.
 */
function worked(): number {
  const [nanoseconds] = readFileSync('/proc/thread-self/schedstat', 'utf8').split(' ');
  return Number(nanoseconds) / 1e6;
}

/** How long one run takes, out of as many as it takes to tell: a short one is not measurable. */
function cost<T>(run: (input: T) => unknown, input: T): number {
  const started = worked();
  let runs = 0;
  let took = 0;
  while (took < 20) {
    run(input);
    runs++;
    took = worked() - started;
  }
  return took / runs;
}

/**
 * How many times as long `run` takes for four times the input: about 4 when it is linear, 16 when it
 * is quadratic. Growth, not speed, and no time on the clock: a slow or busy machine gives the same
 * answer. That machine may need a while, so give the test the time.
 */
export function growth<T>(run: (input: T) => unknown, make: (times: number) => T): number {
  const [short, long] = [make(1), make(4)];
  // In turns, and the lowest of each: Node makes the code faster at some point on the way, and later
  // on a busy machine. Measured before that for one and after it for the other, it says nothing.
  const costs = Array.from({ length: 6 }, () => [cost(run, short), cost(run, long)] as const);
  return Math.min(...costs.map((c) => c[1])) / Math.min(...costs.map((c) => c[0]));
}

/** Between the two. */
export const LINEAR = 10;
