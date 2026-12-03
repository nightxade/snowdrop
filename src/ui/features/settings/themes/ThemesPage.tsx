import { FileUp, ShieldAlert, TriangleAlert } from 'lucide-react';
import { useRef, useState } from 'react';
import type { CustomThemeData } from '@/core/stores';
import {
  exportTheme,
  parseThemeJson,
  parseTokenBlock,
  resolvedThemeTokens,
  type Theme,
} from '@/core/themes';
import { useSnowdrop } from '@/ui/hooks';
import { Button, Modal } from '@/ui/primitives';
import { downloadText } from '../download';
import { SettingRow } from '../rows/SettingRow';
import { SettingsSection } from '../rows/SettingsSection';
import { ThemeCards } from './ThemeCards';
import { SafeModeHint } from '../rows/SafeModeHint';
import { PROBATION_SECONDS, ProbationBar, useProbation } from './probation';
import styles from './themes.module.css';

const MAX_FILE = 200_000;

interface Trial {
  themeId: string;
  /** What to go back to. */
  previousThemeId: string;
  /** The theme it replaced (same id), restored on revert; null if it was new. */
  replaced: CustomThemeData | null;
}

type Status = { tone: 'danger' | 'warning' | 'success'; lines: string[] } | null;

export function ThemesPage() {
  const { stores, safeMode } = useSnowdrop();
  const input = useRef<HTMLInputElement>(null);
  const [status, setStatus] = useState<Status>(null);
  const [confirmReplace, setConfirmReplace] = useState<{
    theme: CustomThemeData;
    warnings: string[];
  } | null>(null);
  // What undoing a trial means: the unkept import goes (the theme it replaced comes back), and so
  // does the switch to it, unless the user has picked another theme meanwhile (that pick stays).
  const restore = (t: Trial) => {
    const s = stores.settings.getState();
    if (s.appearance.themeId === t.themeId) s.update('appearance', { themeId: t.previousThemeId });
    if (t.replaced) s.saveCustomTheme(t.replaced);
    else s.removeCustomTheme(t.themeId);
  };

  // Reverting needs no click (the countdown), so even a theme that hides the bar can't stick;
  // leaving the page counts as not keeping it, exactly like letting the countdown run out.
  const probation = useProbation<Trial>((t, cause) => {
    restore(t);
    if (cause !== 'leave')
      setStatus({ tone: 'warning', lines: ['Reverted. The imported theme was not kept.'] });
  });
  const trial = probation.running;

  const apply = (theme: CustomThemeData, warnings: string[]) => {
    // A trial still running ends first, so the one that starts now remembers the real theme before
    // the first import and the theme that import replaced, not the first import itself.
    const running = probation.current();
    if (running) {
      restore(running);
      probation.end();
    }
    const s = stores.settings.getState();
    const replaced = s.customThemes.find((t) => t.id === theme.id) ?? null;
    const previousThemeId = s.appearance.themeId;
    s.saveCustomTheme(theme);
    s.update('appearance', { themeId: theme.id });
    // Tokens alone can hide the UI too (a transparent text colour), so every import is a trial.
    probation.begin({ themeId: theme.id, previousThemeId, replaced });
    setStatus({
      tone: warnings.length > 0 ? 'warning' : 'success',
      lines: [
        `${replaced ? 'Replaced' : 'Imported'} “${theme.name}” and switched to it.`,
        ...warnings,
      ],
    });
  };

  const onExport = async (theme: Theme) => {
    // Built-in ids are reserved, so an exported built-in imports as a copy. Its
    // overrides are sparse (Dusk has none), so the file carries every resolved value.
    const builtin = !stores.settings.getState().customThemes.some((t) => t.id === theme.id);
    let data = theme;
    if (builtin) {
      const { default: base } = await import('@/ui/styles/tokens.css?raw');
      data = {
        ...theme,
        id: `${theme.id}-copy`,
        name: `${theme.name} copy`,
        tokens: resolvedThemeTokens(theme, parseTokenBlock(base)),
      };
    }
    downloadText(`${data.id}.snowdrop-theme.json`, exportTheme(data));
  };

  const onFile = async (file: File) => {
    if (file.size > MAX_FILE) {
      setStatus({ tone: 'danger', lines: ['That file is too large to be a theme (200 kB max).'] });
      return;
    }
    const result = parseThemeJson(await file.text());
    if (!result.ok) {
      setStatus({ tone: 'danger', lines: result.errors.slice(0, 6) });
      return;
    }
    // Same id as a theme you already have: ask before overwriting it.
    if (stores.settings.getState().customThemes.some((t) => t.id === result.theme.id)) {
      setConfirmReplace({ theme: result.theme, warnings: result.warnings });
      return;
    }
    apply(result.theme, result.warnings);
  };

  return (
    <>
      <SettingsSection>
        <SettingRow
          id="themes.builtin"
          label="Themes"
          description="Pick one to apply it. Hover a theme to export it as a starting point for your own."
          stacked
          control={
            <ThemeCards
              label="Themes"
              manage
              onExport={(theme) => {
                void onExport(theme);
              }}
            />
          }
        />
        <SettingRow
          id="themes.import"
          label="Import a theme"
          description={
            <>
              A JSON file with <code>name</code>, <code>tokens</code> (design token names such as{' '}
              <code>accent</code> or <code>bg-chat</code>, with CSS values) and optional{' '}
              <code>css</code>. Tokens you leave out keep Dusk’s values. An imported theme applies
              for {PROBATION_SECONDS} seconds first, so you can back out.{' '}
              <SafeModeHint cause="one" />
            </>
          }
          control={
            <>
              <input
                ref={input}
                type="file"
                accept="application/json,.json"
                className={styles.file}
                tabIndex={-1}
                aria-hidden
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  e.target.value = '';
                  if (file) void onFile(file);
                }}
              />
              <Button icon={<FileUp size={16} />} onClick={() => input.current?.click()}>
                Choose file
              </Button>
            </>
          }
          noteTone={status?.tone ?? 'info'}
          note={
            status && (
              <span className={styles.status}>
                {status.tone !== 'success' && <TriangleAlert size={14} aria-hidden />}
                <span>
                  {status.lines.map((line) => (
                    <span key={line} className={styles.statusLine}>
                      {line}
                    </span>
                  ))}
                </span>
              </span>
            )
          }
        />
      </SettingsSection>
      {safeMode && (
        <p className={styles.safe} role="status">
          <ShieldAlert size={16} aria-hidden />
          Safe mode is on: imported themes and Custom CSS aren’t applied until you open Snowdrop
          normally again.
        </p>
      )}
      {trial && (
        <ProbationBar
          question="Keep this theme?"
          secondsLeft={trial.secondsLeft}
          onKeep={probation.end}
          onRevert={probation.revert}
        />
      )}
      {confirmReplace && (
        <Modal
          open
          size="sm"
          onOpenChange={(open) => {
            if (!open) setConfirmReplace(null);
          }}
          title={`Replace “${confirmReplace.theme.name}”?`}
          description="You already have a theme with this id. Importing replaces it."
          footer={
            <>
              <Button
                variant="ghost"
                data-autofocus
                onClick={() => {
                  setConfirmReplace(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  apply(confirmReplace.theme, confirmReplace.warnings);
                  setConfirmReplace(null);
                }}
              >
                Replace theme
              </Button>
            </>
          }
        />
      )}
    </>
  );
}
