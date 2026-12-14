// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import { createAttachmentStager } from './attachmentScratch';
import type { TauriBytesIpc } from './ipc';

function fakeIpc(overrides: Partial<TauriBytesIpc> = {}) {
  const calls: Array<{ command: string; detail: unknown }> = [];
  const ipc: TauriBytesIpc = {
    invoke: vi.fn((command: string, args?: Record<string, unknown>) => {
      calls.push({ command, detail: args });
      return Promise.resolve(undefined as never);
    }),
    invokeBytes: vi.fn((command: string, bytes: ArrayBuffer, headers: Record<string, string>) => {
      calls.push({ command, detail: { size: bytes.byteLength, headers } });
      return Promise.resolve('/run/user/1000/snowdrop/outgoing/abc/f.bin' as never);
    }),
    listen: vi.fn(() => Promise.resolve(() => undefined)),
    ...overrides,
  };
  return { ipc, calls };
}

describe('the desktop attachment stager', () => {
  it('sends the raw bytes with the file name percent-encoded in a header and answers the path', async () => {
    const { ipc, calls } = fakeIpc();
    const stager = createAttachmentStager(ipc);
    const path = await stager.stage(new Blob([new Uint8Array(5)]), 'my résumé;1.pdf');
    expect(path).toBe('/run/user/1000/snowdrop/outgoing/abc/f.bin');
    expect(calls).toEqual([
      {
        command: 'attachment_scratch_write',
        detail: { size: 5, headers: { 'x-file-name': encodeURIComponent('my résumé;1.pdf') } },
      },
    ]);
  });

  it('removes by path', async () => {
    const { ipc, calls } = fakeIpc();
    await createAttachmentStager(ipc).remove('/p/f');
    expect(calls).toEqual([{ command: 'attachment_scratch_remove', detail: { path: '/p/f' } }]);
  });

  it('turns a refusal from the shell into an error', async () => {
    const { ipc } = fakeIpc({
      // Tauri rejects with the command's `{ kind, message }` object, not an Error.
      // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
      invokeBytes: () => Promise.reject({ kind: 'no-ram-dir', message: 'no folder' }),
    });
    await expect(createAttachmentStager(ipc).stage(new Blob(['x']), 'a')).rejects.toThrow();
  });
});
