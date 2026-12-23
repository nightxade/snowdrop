/**
 * For test files that mount the whole app: import this file. It does two things such a file needs on
 * a busy machine, and nothing about what its tests check.
 *
 * - The chunks the app loads lazily are loaded with the test file. The first import in a test worker
 *   also compiles the chunk (the settings chunk takes seconds), which would otherwise be charged to
 *   whichever test or `findBy` asked for it first. The app still loads them through `lazy()`.
 * - The tests get a longer time limit. One boots the app and drives it: 1 to 2.5 s of pure CPU work
 *   alone, and several times that with every core taken, past Vitest's 5 s. A test that times out
 *   also goes on running, and breaks the ones after it in the same file.
 */
import { vi } from 'vitest';
import '@/core/backend/mock';
import '@/ui/features/chat/header/SearchPanel';
import '@/ui/features/forward';
import '@/ui/features/groups';
import '@/ui/features/newChat';
import '@/ui/features/onboarding';
import '@/ui/features/safety';
import '@/ui/features/search';
import '@/ui/features/settings';
import '@/ui/features/spaces';
import '@/ui/features/switcher';

vi.setConfig({ testTimeout: 20_000 });
