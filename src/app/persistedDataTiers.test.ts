/** Every storage key Snowdrop writes has a tier (docs/agents/ENCRYPTION.md, "Two tiers"). */
import { describe, expect, it } from 'vitest';
import { APPEARANCE_BOOT_KEY } from '@/core/persistence';
import { HISTORY_IMPORT_KEY_PREFIX } from '@/core/services/historyImport';
import { DELETED_MESSAGES_KEY_PREFIX } from '@/core/services/deletedMessages';
import { SENT_MARKERS_KEY_PREFIX } from '@/core/services/sentMarkers';
import { localSchema, PERSISTED_DATA_TIERS, settingsSchema, spacesSchema } from '@/core/stores';

describe('the persisted data other than settings', () => {
  const keys = [
    settingsSchema.key,
    spacesSchema.key,
    localSchema.key,
    APPEARANCE_BOOT_KEY,
    SENT_MARKERS_KEY_PREFIX,
    HISTORY_IMPORT_KEY_PREFIX,
    DELETED_MESSAGES_KEY_PREFIX,
    'snowdrop.pendingHistoryClear',
  ];

  it('has a tier and a reason for every key the app writes', () => {
    for (const key of keys) {
      if (key === settingsSchema.key) continue; // per setting, in SETTINGS_TIERS
      const entry = PERSISTED_DATA_TIERS.find((e) => e.key === key);
      expect(entry, key).toBeDefined();
      expect(entry?.reason.length).toBeGreaterThan(12);
    }
  });

  it('keeps everything private except the plaintext appearance mirror', () => {
    const config = PERSISTED_DATA_TIERS.filter((e) => e.tier === 'config').map((e) => e.key);
    expect(config).toEqual([APPEARANCE_BOOT_KEY]);
  });
});
