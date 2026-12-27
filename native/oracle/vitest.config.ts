import { fileURLToPath, URL } from 'node:url';
import { defineConfig } from 'vitest/config';

/** Runs the current TypeScript over many inputs and writes what it answers, for the Rust tests to replay. */
export default defineConfig({
  root: fileURLToPath(new URL('../..', import.meta.url)),
  resolve: { alias: { '@': fileURLToPath(new URL('../../src', import.meta.url)) } },
  test: {
    environment: 'node',
    include: ['native/oracle/**/*.golden.{ts,tsx}'],
    // They write files, beside a compiler that wants the whole machine: only one that hangs is late.
    testTimeout: 60_000,
    env: { TZ: 'UTC', LANG: 'en_GB.UTF-8' },
  },
});
