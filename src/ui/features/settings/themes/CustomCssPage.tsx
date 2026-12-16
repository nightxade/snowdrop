import { ChevronRight, RotateCcw, ShieldAlert, TriangleAlert } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useStore } from 'zustand';
import { MAX_CSS, removedSummary, sanitizeUserCss, STYLE_HOOKS, TOKEN_NAMES } from '@/core/themes';
import { useSnowdrop } from '@/ui/hooks';
import { Button, ConfirmDialog } from '@/ui/primitives';
import { CodeEditor } from '@/ui/primitives/CodeEditor';
import { SettingRow } from '../rows/SettingRow';
import { SettingsSection } from '../rows/SettingsSection';
import { SafeModeHint } from '../rows/SafeModeHint';
import { PROBATION_SECONDS, ProbationBar, useProbation } from './probation';
import styles from './customcss.module.css';

const APPLY_DELAY_MS = 300;

const PLACEHOLDER = `/* Example: roomier messages and a softer mention tint */
[data-snowdrop='message'] {
  padding-block: 4px;
}

:root {
  --snowdrop-mention-bg: rgba(95, 191, 159, 0.06);
}`;

export function CustomCssPage() {
  const { stores, safeMode } = useSnowdrop();
  const saved = useStore(stores.settings, (s) => s.customCss);
  const [draft, setDraft] = useState(saved);
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState(false);
  const [confirmingClear, setConfirmingClear] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latest = useRef(draft);
  useEffect(() => {
    latest.current = draft;
  }, [draft]);
  // The last CSS the user kept (or the page opened with): where a revert goes back to.
  const kept = useRef(saved);

  // Edits preview live but are on probation (like a theme import, T2): without Keep they go back to
  // `kept` by themselves, so CSS that hides the bar can't stick. Leaving the page counts as not keeping.
  const probation = useProbation<string>((back, cause) => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    stores.settings.getState().setCustomCss(back);
    if (cause === 'leave') return;
    setDraft(back);
    setPending(false);
    stores.ui.getState().pushToast({
      message: 'Custom CSS reverted: it was not kept',
      kind: 'info',
      source: 'core',
    });
  });

  // Apply on unmount too, so closing settings mid-pause doesn't lose the last keystrokes (unless
  // they are on probation: closing Settings reverts those).
  useEffect(
    () => () => {
      if (timer.current) {
        clearTimeout(timer.current);
        if (probation.current() === null) stores.settings.getState().setCustomCss(latest.current);
      }
    },
    // The probation handle is recreated every render; its `current` reads a ref.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [stores],
  );

  const change = (css: string) => {
    // Too much for the stylesheet: refused whole, the CSS stays as it was (as a theme file's is).
    if (css.length > MAX_CSS) {
      setRefused(true);
      return;
    }
    setRefused(false);
    setDraft(css);
    setPending(true);
    // Empty styles can't hide anything, and what is back to the kept CSS has nothing to revert.
    if (css.trim() === '' || css === kept.current) probation.end();
    else probation.begin(kept.current);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      stores.settings.getState().setCustomCss(css);
      setPending(false);
    }, APPLY_DELAY_MS);
  };

  const keep = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    stores.settings.getState().setCustomCss(latest.current);
    setPending(false);
    kept.current = latest.current;
    probation.end();
  };

  const clear = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    setPending(false);
    setRefused(false);
    kept.current = '';
    probation.end();
    setDraft('');
    stores.settings.getState().setCustomCss('');
    stores.ui.getState().pushToast({
      message: 'Custom CSS cleared',
      kind: 'info',
      source: 'core',
    });
  };

  const summary = removedSummary(sanitizeUserCss(draft).removed);
  const lines = draft ? draft.split('\n').length : 0;

  return (
    <>
      {safeMode && (
        <p className={styles.safe} role="status">
          <ShieldAlert size={16} aria-hidden />
          Safe mode is on: this CSS isn’t applied until you open Snowdrop normally again.
        </p>
      )}
      <SettingsSection>
        <SettingRow
          id="custom-css.editor"
          label="Editor"
          description={
            <>
              Applied live, a moment after you stop typing, then kept only when you press Keep:
              after {PROBATION_SECONDS} seconds your CSS goes back to what you last kept. Tab
              indents; press Esc to Tab out. <SafeModeHint cause="something here" />
            </>
          }
          stacked
          control={
            <div className={styles.editorWrap}>
              <CodeEditor
                className={styles.editor}
                label="Custom CSS"
                value={draft}
                placeholder={PLACEHOLDER}
                onValueChange={change}
              />
              <div className={styles.bar}>
                <span className={styles.state} aria-live="polite">
                  {pending
                    ? 'Applying…'
                    : draft
                      ? `Applied · ${lines} line${lines === 1 ? '' : 's'}`
                      : 'Empty'}
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  icon={<RotateCcw size={14} />}
                  disabled={!draft}
                  // Handwritten CSS is gone for good once cleared: ask first (T21).
                  onClick={() => {
                    setConfirmingClear(true);
                  }}
                >
                  Reset
                </Button>
              </div>
            </div>
          }
          noteTone="warning"
          note={
            refused ? (
              <>
                <TriangleAlert size={14} aria-hidden />
                That CSS is too large ({MAX_CSS / 1000} kB max), so it was not applied. Your CSS was
                left as it was.
              </>
            ) : summary ? (
              <>
                <TriangleAlert size={14} aria-hidden />
                {summary} (@import, url(), image-set()). Custom CSS can’t load anything from the
                internet: that would tell other servers when you use Snowdrop. Paste styles in
                directly; images can be data: URLs.
              </>
            ) : undefined
          }
        />
        <SettingRow id="custom-css.hooks" label="Styling hooks" stacked>
          <details className={styles.help}>
            <summary className={styles.summary}>
              <ChevronRight size={16} aria-hidden className={styles.chevron} />
              Stable selectors and tokens
            </summary>
            <div className={styles.helpBody}>
              <p>
                Class names change between versions; these don’t. Target regions with{' '}
                <code>[data-snowdrop='name']</code>:
              </p>
              <dl className={styles.hooks}>
                {STYLE_HOOKS.map((h) => (
                  <div key={h.hook} className={styles.hookRow}>
                    <dt>
                      <code>{h.hook}</code>
                    </dt>
                    <dd>{h.what}</dd>
                  </div>
                ))}
              </dl>
              <p>
                Colours, spacing and type are custom properties named <code>--snowdrop-*</code>,
                e.g.{' '}
                {TOKEN_NAMES.slice(0, 6).map((t, i) => (
                  <span key={t}>
                    {i > 0 && ', '}
                    <code>--snowdrop-{t}</code>
                  </span>
                ))}{' '}
                ({TOKEN_NAMES.length} in all). The root element also carries <code>data-theme</code>
                and <code>data-theme-kind</code>.
              </p>
            </div>
          </details>
        </SettingRow>
      </SettingsSection>
      {confirmingClear && (
        <ConfirmDialog
          title="Clear your custom CSS?"
          description="All of it is deleted, with no undo."
          confirmLabel="Clear CSS"
          danger
          // Reset goes inert once the CSS is empty: focus moves to the editor.
          returnFocus={() => document.querySelector<HTMLElement>('[aria-label="Custom CSS"]')}
          run={() => {
            clear();
            return Promise.resolve(null);
          }}
          onClose={() => {
            setConfirmingClear(false);
          }}
        />
      )}
      {probation.running && (
        <ProbationBar
          question="Keep these styles?"
          secondsLeft={probation.running.secondsLeft}
          onKeep={keep}
          onRevert={probation.revert}
        />
      )}
    </>
  );
}
