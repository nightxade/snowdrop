/**
 * The webview side of the plain config tier (src-tauri/src/configdir.rs, the `config_tier_*`
 * commands and the `snowdrop://config-changed` event). Everything that comes back is decoded
 * here, because the files behind it are written by other programs.
 */
import { ignore } from '@/core/lib';
import { emptyRecord, isRecord } from '@/core/persistence';
import type {
  ConfigFileEntry,
  ConfigSnapshot,
  ConfigTierPort,
  WriteOutcome,
} from '@/core/configTier';
import { IpcValidationError, tauriIpc, type TauriIpc } from './ipc';

/** Emitted by the Rust watcher with a whole snapshot (configdir.rs `EVENT_CONFIG_CHANGED`). */
export const EVENT_CONFIG_CHANGED = 'snowdrop://config-changed';

const text = (v: unknown): string | null => (typeof v === 'string' ? v : null);

function decodeEntry(command: string, value: unknown): ConfigFileEntry {
  if (!isRecord(value)) throw new IpcValidationError(`${command}: a file entry is not an object`);
  return { text: text(value.text), raw: text(value.raw), error: text(value.error) };
}

export function decodeConfigSnapshot(command: string, value: unknown): ConfigSnapshot {
  if (!isRecord(value) || !isRecord(value.themes))
    throw new IpcValidationError(`${command}: not a config snapshot`);
  const themes = emptyRecord<ConfigFileEntry>();
  for (const [file, entry] of Object.entries(value.themes))
    themes[file] = decodeEntry(command, entry);
  return {
    config: decodeEntry(command, value.config),
    css: decodeEntry(command, value.css),
    themes: { ...themes },
  };
}

function decodeOutcome(command: string, value: unknown): WriteOutcome {
  if (isRecord(value) && value.status === 'written') return { status: 'written' };
  if (isRecord(value) && value.status === 'conflict')
    return { status: 'conflict', current: decodeEntry(command, value.current) };
  throw new IpcValidationError(`${command}: not a write outcome`);
}

export function tauriConfigTier(ipc: TauriIpc = tauriIpc): ConfigTierPort {
  return {
    read: async () =>
      decodeConfigSnapshot('config_tier_read', await ipc.invoke('config_tier_read')),
    write: async (rel, body, base) =>
      decodeOutcome(
        'config_tier_write',
        await ipc.invoke('config_tier_write', { rel, text: body, base }),
      ),
    remove: async (rel, base) =>
      decodeOutcome('config_tier_remove', await ipc.invoke('config_tier_remove', { rel, base })),
    onChange: (handler) =>
      ipc.listen<unknown>(EVENT_CONFIG_CHANGED, (payload) => {
        try {
          handler(decodeConfigSnapshot(EVENT_CONFIG_CHANGED, payload));
        } catch (error) {
          ignore(
            error,
            'a snapshot that does not decode is dropped; the next event reads the files',
          );
        }
      }),
  };
}
