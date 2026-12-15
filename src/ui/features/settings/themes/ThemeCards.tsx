import { Download, Trash2 } from 'lucide-react';
import { useId, type CSSProperties } from 'react';
import { useStore } from 'zustand';
import { BUILTIN_THEMES, groupThemesByFamily, toTheme, type Theme } from '@/core/themes';
import { useStores } from '@/ui/hooks';
import { IconButton } from '@/ui/primitives';
import styles from './themes.module.css';

export function useAllThemes(): { builtin: readonly Theme[]; custom: Theme[] } {
  const stores = useStores();
  const custom = useStore(stores.settings, (s) => s.customThemes);
  return { builtin: BUILTIN_THEMES, custom: custom.map(toTheme) };
}

/**
 * A miniature Snowdrop painted with a theme's own colours: rail, sidebar,
 * two messages and the composer. Built from `theme.preview`, so it shows the
 * theme whatever theme is active.
 */
export function ThemePreview({ theme }: { theme: Theme }) {
  const [rail, chat, text, accent] = theme.preview;
  return (
    <span
      className={styles.preview}
      style={
        {
          '--p-rail': rail,
          '--p-chat': chat,
          '--p-text': text,
          '--p-accent': accent,
        } as CSSProperties
      }
      aria-hidden
    >
      <span className={styles.pRail}>
        <span className={styles.pTile} data-on="" />
        <span className={styles.pTile} />
        <span className={styles.pTile} />
      </span>
      <span className={styles.pSidebar}>
        <span className={styles.pLine} data-w="70" />
        <span className={styles.pRow} data-on="">
          <span className={styles.pLine} data-w="60" />
        </span>
        <span className={styles.pLine} data-w="80" />
        <span className={styles.pLine} data-w="50" />
      </span>
      <span className={styles.pChat}>
        <span className={styles.pMsg}>
          <span className={styles.pAvatar} />
          <span className={styles.pBody}>
            <span className={styles.pName} />
            <span className={styles.pLine} data-w="90" />
            <span className={styles.pLine} data-w="60" />
          </span>
        </span>
        <span className={styles.pMsg}>
          <span className={styles.pAvatar} data-alt="" />
          <span className={styles.pBody}>
            <span className={styles.pName} data-alt="" />
            <span className={styles.pLine} data-w="75" />
          </span>
        </span>
        <span className={styles.pComposer}>
          <span className={styles.pSend} />
        </span>
      </span>
    </span>
  );
}

export interface ThemeCardsProps {
  /** Show export/delete actions on custom themes. */
  manage?: boolean;
  onExport?: (theme: Theme) => void;
  label: string;
}

/**
 * Theme picker: native radios (arrow keys move between themes, across families) styled as
 * preview cards. The cards are grouped by family under a heading: Snowdrop's own themes first,
 * then each palette family with its variants side by side, then any imported themes.
 */
export function ThemeCards({ manage, onExport, label }: ThemeCardsProps) {
  const stores = useStores();
  // One radio group per instance: Appearance and Themes both show cards, and
  // settings search can show both at once.
  const group = useId();
  const themeId = useStore(stores.settings, (s) => s.appearance.themeId);
  const { builtin, custom } = useAllThemes();
  // An unknown id falls back to Dusk in the engine; reflect that here.
  const active = [...builtin, ...custom].some((t) => t.id === themeId) ? themeId : 'dusk';
  const groups = [
    ...groupThemesByFamily(builtin).map((g) => ({ ...g, imported: false })),
    ...(custom.length > 0 ? [{ family: 'Imported', themes: custom, imported: true }] : []),
  ];
  return (
    <div className={styles.groups} role="radiogroup" aria-label={label}>
      {groups.map((g) => {
        const headingId = `${group}-${g.family.replace(/[^a-z0-9]+/giu, '-')}`;
        return (
          <div key={g.family} className={styles.group} role="group" aria-labelledby={headingId}>
            <span id={headingId} className={styles.groupName}>
              {g.family}
            </span>
            <div className={styles.cards}>
              {g.themes.map((theme) => (
                <div key={theme.id} className={styles.cardWrap}>
                  <label className={styles.card} data-theme-card={theme.id}>
                    <input
                      type="radio"
                      name={group}
                      className={styles.radio}
                      value={theme.id}
                      checked={active === theme.id}
                      onChange={() => {
                        stores.settings.getState().update('appearance', { themeId: theme.id });
                      }}
                    />
                    <ThemePreview theme={theme} />
                    <span className={styles.cardText}>
                      <span className={styles.cardName}>{theme.name}</span>
                      <span className={styles.cardKind}>
                        {g.imported ? 'Imported' : theme.kind === 'light' ? 'Light' : 'Dark'}
                      </span>
                    </span>
                  </label>
                  {manage && (
                    <span className={styles.cardActions}>
                      <IconButton
                        size="sm"
                        label={`Export ${theme.name}`}
                        icon={<Download />}
                        onClick={() => onExport?.(theme)}
                      />
                      {g.imported && (
                        <IconButton
                          size="sm"
                          label={`Delete ${theme.name}`}
                          icon={<Trash2 />}
                          onClick={() => {
                            // No confirmation to click through: it goes, and Undo brings it back.
                            const settings = stores.settings.getState();
                            const gone = settings.customThemes.find((t) => t.id === theme.id);
                            settings.removeCustomTheme(theme.id);
                            if (!gone) return;
                            stores.ui.getState().pushToast({
                              message: `Deleted the theme “${theme.name}”`,
                              kind: 'info',
                              source: 'core',
                              action: {
                                label: 'Undo',
                                run: () => {
                                  stores.settings.getState().saveCustomTheme(gone);
                                },
                              },
                            });
                          }}
                        />
                      )}
                    </span>
                  )}
                </div>
              ))}
            </div>
          </div>
        );
      })}
    </div>
  );
}
