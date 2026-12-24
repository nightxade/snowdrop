import { RotateCcw, TriangleAlert } from 'lucide-react';
import { CoreCommand } from '@/core/commands';
import {
  accentContext,
  ACCENT_PRESETS,
  contrastRatio,
  deriveAccentTokens,
  findTheme,
  FONT_SIZES,
  nearestFontSize,
  nearestZoom,
  ZOOM_STEPS,
  zoomPercent,
} from '@/core/themes';
import { useKeybindLabel, useSnowdrop } from '@/ui/hooks';
import { Button, ColorField, Kbd, Segmented, Select, Switch } from '@/ui/primitives';
import { SettingRow } from '../rows/SettingRow';
import { SettingsSection } from '../rows/SettingsSection';
import { useAllThemes } from '../themes/ThemeCards';
import { ThemePicker } from '../themes/ThemePicker';
import { useSettingsSection } from '../useSettingsSection';
import { AppearancePreview } from './AppearancePreview';

const WALLPAPER_GUIDE =
  'https://github.com/nightxade/snowdrop/blob/main/docs/THEMING.md#match-your-wallpaper';

/** Text-on-accent contrast for a custom accent (the engine picks the better of dark/white). */
function accentContrast(accent: string, kind: 'dark' | 'light'): number {
  const on = deriveAccentTokens(accent, kind)['text-on-accent'];
  return on ? contrastRatio(accent, on) : 21;
}

export function AppearancePage() {
  const [a, set] = useSettingsSection('appearance');
  const { desktop } = useSnowdrop();
  const zoomIn = useKeybindLabel(CoreCommand.ZoomIn);
  const zoomOut = useKeybindLabel(CoreCommand.ZoomOut);
  const zoomReset = useKeybindLabel(CoreCommand.ZoomReset);
  const { custom } = useAllThemes();
  const theme = findTheme(a.themeId, custom);
  const ratio = a.accent ? accentContrast(a.accent, theme.kind) : null;
  // Against the chat background (buttons, rings, the mention bar): 3:1 for non-text UI.
  const { accent, background } = accentContext(theme, a.accent);
  const surface = a.accent ? contrastRatio(accent, background) : null;
  return (
    <>
      <SettingsSection id="theme">
        <SettingRow
          id="appearance.theme"
          label="Theme"
          description={
            // Only the desktop app has a themes folder for other programs to write to.
            desktop && (
              <>
                Snowdrop can also{' '}
                <a href={WALLPAPER_GUIDE} target="_blank" rel="noopener noreferrer">
                  follow your wallpaper’s colours
                </a>
                .
              </>
            )
          }
          stacked
          control={(ids) => <ThemePicker ids={ids} label="Theme" />}
        />
        <SettingRow
          id="appearance.accent"
          label="Accent colour"
          description="Used for selection, buttons and your mentions. Hover and pressed shades are derived from it."
          stacked
          control={
            <div>
              <ColorField
                label="Accent colour"
                value={a.accent ?? theme.preview[3]}
                presets={ACCENT_PRESETS}
                onValueChange={(accent) => {
                  set({ accent });
                }}
              />
            </div>
          }
          note={
            (ratio !== null && ratio < 4.5) || (surface !== null && surface < 3) ? (
              <>
                <TriangleAlert size={14} aria-hidden />
                <span>
                  {ratio !== null && ratio < 4.5 && (
                    <>
                      Text on this colour has a contrast of {ratio.toFixed(1)}:1 (readable text
                      needs 4.5:1).{' '}
                    </>
                  )}
                  {surface !== null && surface < 3 && (
                    <>
                      It stands out only {surface.toFixed(1)}:1 from the {theme.name} background
                      (buttons and rings need 3:1).{' '}
                    </>
                  )}
                  Pick a deeper or brighter shade. Accent-coloured text is adjusted automatically to
                  stay readable.
                </span>
              </>
            ) : undefined
          }
          noteTone="warning"
        >
          {a.accent && (
            <Button
              size="sm"
              variant="ghost"
              icon={<RotateCcw size={14} />}
              onClick={() => {
                set({ accent: null });
              }}
            >
              Use {theme.name}’s accent
            </Button>
          )}
        </SettingRow>
      </SettingsSection>
      <SettingsSection id="shell" title="Layout">
        <SettingRow
          id="appearance.shell"
          label="Layout"
          description="TUI boxes every region with a titled border, monospace type and a status line. Colours and theme are unchanged."
          control={(ids) => (
            <Segmented
              labelledBy={ids.labelId}
              label="Layout"
              value={a.shell}
              options={[
                { value: 'standard', label: 'Standard' },
                { value: 'tui', label: 'TUI' },
              ]}
              onValueChange={(shell) => {
                set({ shell });
              }}
            />
          )}
        />
      </SettingsSection>
      <SettingsSection id="layout" title="Messages">
        <SettingRow
          id="appearance.preview"
          label="Message preview"
          description={
            a.shell === 'tui' ? 'TUI always shows messages one line per row.' : undefined
          }
          stacked
          control={<AppearancePreview />}
        />
        <SettingRow
          id="appearance.showAvatars"
          label="Show profile pictures in chat"
          description="A picture beside the first message of each sender, and beside people in replies, polls, message details and search."
          control={(ids) => (
            <Switch
              id={ids.id}
              aria-describedby={ids.descriptionId}
              checked={a.showAvatars}
              onCheckedChange={(v) => {
                set({ showAvatars: v });
              }}
            />
          )}
        />
        <SettingRow
          id="appearance.splitHome"
          label="Separate groups and direct messages"
          description="Home lists them in two sections instead of one, most recent first."
          control={(ids) => (
            <Switch
              id={ids.id}
              aria-describedby={ids.descriptionId}
              checked={a.splitHomeByType}
              onCheckedChange={(v) => {
                set({ splitHomeByType: v });
              }}
            />
          )}
        />
        <SettingRow
          id="appearance.clock"
          label="Time format"
          control={(ids) => (
            <Segmented
              labelledBy={ids.labelId}
              label="Time format"
              value={a.clock24h ? '24' : '12'}
              options={[
                { value: '12', label: '12-hour' },
                { value: '24', label: '24-hour' },
              ]}
              onValueChange={(v) => {
                set({ clock24h: v === '24' });
              }}
            />
          )}
        />
      </SettingsSection>
      <SettingsSection id="text" title="Size">
        <SettingRow
          id="appearance.fontSize"
          label="Font size"
          description={
            a.shell === 'tui'
              ? 'Sets the message text size; the interface scales to match. The TUI layout uses slightly smaller text throughout.'
              : 'Sets the message text size; the interface scales to match.'
          }
          control={(ids) => (
            // A dropdown, not a slider: the size rescales the whole UI, so a dragged slider moved
            // out from under the pointer.
            <Select
              id={ids.id}
              aria-describedby={ids.descriptionId}
              value={String(nearestFontSize(a.fontSize))}
              options={FONT_SIZES.map((px) => ({ value: String(px), label: `${px} px` }))}
              onValueChange={(v) => {
                set({ fontSize: Number(v) });
              }}
            />
          )}
        />
        <SettingRow
          id="appearance.zoom"
          label="Zoom"
          description={
            <>
              Scales everything, like browser zoom.{' '}
              {zoomIn && zoomOut && (
                <>
                  <Kbd combo={zoomIn} /> and <Kbd combo={zoomOut} /> step it anywhere in the app
                  {zoomReset && (
                    <>
                      , <Kbd combo={zoomReset} /> resets it
                    </>
                  )}
                  .
                </>
              )}
            </>
          }
          control={(ids) => (
            <Select
              id={ids.id}
              aria-describedby={ids.descriptionId}
              value={String(nearestZoom(a.zoom))}
              options={ZOOM_STEPS.map((z) => ({ value: String(z), label: `${zoomPercent(z)}%` }))}
              onValueChange={(v) => {
                set({ zoom: Number(v) });
              }}
            />
          )}
        />
      </SettingsSection>
    </>
  );
}
