import { ChevronDown } from 'lucide-react';
import { useId, type CSSProperties } from 'react';
import { useStore } from 'zustand';
import { findTheme } from '@/core/themes';
import { useStores } from '@/ui/hooks';
import type { ControlIds } from '../rows/SettingRow';
import { ThemeCards, useAllThemes } from './ThemeCards';
import styles from './themes.module.css';

/**
 * The theme picker as an expandable section: collapsed it is one row naming the current theme (with
 * its colours); expanded it is the full set of cards. Open or closed is view state (the UI store), so
 * it is kept while Settings is open but is not a setting and is not saved.
 */
export function ThemePicker({ ids, label }: { ids: ControlIds; label: string }) {
  const stores = useStores();
  const panel = useId();
  const open = useStore(stores.ui, (s) => s.themesOpen);
  const themeId = useStore(stores.settings, (s) => s.appearance.themeId);
  const { custom } = useAllThemes();
  const theme = findTheme(themeId, custom);
  const [rail, chat, text, accent] = theme.preview;
  return (
    <div className={styles.picker}>
      <button
        type="button"
        id={ids.id}
        className={styles.pickerHeader}
        aria-expanded={open}
        aria-controls={open ? panel : undefined}
        aria-labelledby={`${ids.labelId} ${ids.id}`}
        onClick={() => {
          stores.ui.getState().setThemesOpen(!open);
        }}
      >
        <span
          className={styles.swatch}
          data-theme-swatch=""
          style={
            {
              '--p-rail': rail,
              '--p-chat': chat,
              '--p-text': text,
              '--p-accent': accent,
            } as CSSProperties
          }
          aria-hidden
        />
        <span className={styles.pickerName}>{theme.name}</span>
        <span className={styles.pickerKind}>{theme.kind === 'light' ? 'Light' : 'Dark'}</span>
        <ChevronDown className={styles.pickerChevron} size={16} aria-hidden />
      </button>
      {open && (
        <div id={panel} className={styles.pickerPanel}>
          <ThemeCards label={label} />
        </div>
      )}
    </div>
  );
}
