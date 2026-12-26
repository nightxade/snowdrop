import { tauriIpc, type TauriIpc } from './ipc';

/** The tray menu's "Mark all as read" was chosen (src-tauri/src/tray.rs, `EVENT_MARK_ALL_READ`). */
export const EVENT_MARK_ALL_READ = 'snowdrop://mark-all-read';

export function onMarkAllRead(handler: () => void, ipc: TauriIpc = tauriIpc): Promise<() => void> {
  return ipc.listen<unknown>(EVENT_MARK_ALL_READ, () => {
    handler();
  });
}
