/**
 * Loaded into every test file (`test.setupFiles`). The app imports chunks it has
 * not been asked for yet (the dialogs are prefetched once it is idle), so a test
 * that mounts it can end with an import still on its way. Vitest then tears the
 * environment down under it and fails the run with `EnvironmentTeardownError`,
 * blaming whichever file it was, on a busy machine only.
 */
import { afterAll, vi } from 'vitest';

afterAll(() => vi.dynamicImportSettled());
