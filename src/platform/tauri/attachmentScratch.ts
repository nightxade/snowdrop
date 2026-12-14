/**
 * The webview side of the outgoing attachment folder (src-tauri/src/attachment_scratch.rs): a big file is
 * handed to the shell as raw bytes, which writes it to a private folder in RAM and answers the path, and the
 * request to signal-cli then carries that path instead of one huge base64 string. Only the desktop app's own
 * signal-cli (spawn mode) uses it: an external daemon may be on another machine, where the path means nothing.
 */
import type { AttachmentStager } from '@/core/backend/signal-cli/attachments';
import { toSignalCliError } from './TauriTransport';
import { tauriIpc, type TauriBytesIpc } from './ipc';

export function createAttachmentStager(ipc: TauriBytesIpc = tauriIpc): AttachmentStager {
  return {
    async stage(data, fileName) {
      try {
        return await ipc.invokeBytes<string>('attachment_scratch_write', await data.arrayBuffer(), {
          'x-file-name': encodeURIComponent(fileName),
        });
      } catch (error) {
        throw toSignalCliError(error);
      }
    },
    async remove(path) {
      await ipc.invoke('attachment_scratch_remove', { path });
    },
  };
}
