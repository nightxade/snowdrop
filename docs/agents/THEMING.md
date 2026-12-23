# Theming: internals

User reference: [../THEMING.md](../THEMING.md). `src/test/styleHooks.test.ts` checks its hook table against
`core/themes/styleHooks.ts`; keep the "Regions" and "Attributes" markers it looks for, or update the test.
Add a token to both `core/themes/tokens.ts` and `ui/styles/tokens.css`.

## How styles are applied

`src/ui/styles/tokens.css` defines every token on `:root`; those values _are_
the default theme, Dusk. The theme engine (`applyAppearance` in
`src/core/themes/engine.ts`) then keeps three `<style>` tags at the end of
`<head>`, in this cascade order:

| Tag                    | Contents                                                                                                       |
| ---------------------- | -------------------------------------------------------------------------------------------------------------- |
| `#snowdrop-theme`      | `:root { … }` with the active theme's tokens, accent overrides and derived tokens, then the theme's own `css`. |
| `#snowdrop-plugins`    | CSS injected by enabled plugins (`ctx.styles.inject`).                                                         |
| `#snowdrop-custom-css` | Your Custom CSS, sanitised.                                                                                    |

So Custom CSS beats plugins, which beat the theme. Tokens a theme leaves out
keep their `tokens.css` (Dusk) values, also in light themes.

The engine also sets attributes on `<html>` that CSS can use:
`data-theme` (theme id), `data-theme-kind` (`dark` | `light`),
`data-shell="tui"` (absent for the standard
shell; see [TUI layout](#tui-layout)), `data-reduced-motion` (`on` |
`off`, absent = follow the OS), `data-saturation-adjusted`,
`data-focus="strong"` and `data-targets="large"` (Accessibility settings).

## Palette themes

`palettes.ts` (`PALETTE_THEMES`): values are upstream palette colours, derived from them, or shifted in OKLCH
lightness by the least amount reaching 4.5:1. `PALETTE_META` records which, and `palettes.test.ts` enforces
it. Licences are in `THIRD_PARTY_NOTICES.md`.

## Accent colour

**Settings → Appearance → Accent** offers presets (`ACCENT_PRESETS`: Snowdrop,
Copper, Amber, Moss, Sky, Indigo, Violet, Rose, Slate) or any hex colour. An
accent override replaces the theme's accent family with tokens derived from
that one colour (`deriveAccentTokens`):

| Token                                 | Derived as                                                       |
| ------------------------------------- | ---------------------------------------------------------------- |
| `accent`, `mention-bar`, `focus-ring` | the colour itself                                                |
| `accent-hover`                        | OKLCH lightness +0.05 on dark themes, −0.05 on light             |
| `accent-active`                       | the opposite direction, 0.06                                     |
| `accent-soft`                         | 16 % alpha                                                       |
| `mention-bg`, `mention-pill-bg`       | 10 % and 22 % alpha                                              |
| `text-on-accent`                      | `#08130e` or `#ffffff`, whichever contrasts more with the accent |

**`accent-text`** is the accent used _as text_ (links in the UI, selected
labels). It is always computed by the engine, with or without an override
(`deriveAccentText`): if the accent already reaches 4.5:1 on every surface
text sits on (`textSurfaces`: `bg-chat`, `bg-sidebar`, `bg-elevated` and
`bg-floating`, each with the `bg-hover` tint composited over it, plus
`bg-selected` over the chat and sidebar) it is used as is; otherwise its OKLCH
lightness is moved away from the backgrounds (lighter on dark themes, darker
on light ones) in 0.01 steps until the hardest surface reaches 4.5:1, falling
back to white or black. Components use
`--snowdrop-accent-text`, never `--snowdrop-accent`, for accent-coloured text. If
either colour isn't hex (e.g. a custom theme using `rgb()`), the accent is used
unchanged, so give custom themes hex `accent` and surface values.

Imported themes may not set the engine's tokens (`accent-text`, `font-scale`,
`zoom`, `saturation`): an import drops them with a warning. Exporting a
built-in writes every resolved token value (base sheet plus its overrides), so
the file describes the theme completely.

The Appearance page warns when a custom accent gives text-on-accent below
4.5:1, or when the accent itself is below 3:1 against `bg-chat` (buttons, rings
and the mention bar are non-text UI, which needs 3:1).

### Validation rules

Imported files are untrusted (`validateTheme` in `src/core/themes/custom.ts`).
A file is rejected, with every problem listed, when:

- the file is larger than 200 kB, isn't JSON, or isn't an object;
- `name` is missing or longer than 40 characters; `id` doesn't match
  `^[a-z0-9][a-z0-9-]{0,47}$` or is a built-in id; `kind` is something other
  than `dark` / `light`;
- `tokens` isn't an object, contains an unknown token name, or a value that
  isn't a string or isn't valid for the token's kind;
- `css` isn't a string or is over 100 kB.

A token value (`isValidTokenValue` in `src/core/themes/tokenValues.ts`) must:

- be non-empty and at most 200 characters;
- contain none of `\` (escapes), `;` `{` `}` `<` `>` (declaration
  break-outs), `@` (at-rules), comments, or the resource functions `url(`,
  `image-set(`, `image(`, `cross-fade(`, `element(`;
- parse as its kind: `color` as a colour, `length` as a width, `number` as an
  opacity, `font-family`, `shadow` as a box-shadow, `easing` as a timing
  function, `duration` as a transition duration. The browser's
  `CSS.supports()` decides; where it is missing, narrow regular expressions do.

Remote references in `css` don't reject the file: they are removed and the
import reports "Removed N remote references from the theme CSS (privacy)".

After import:

- Importing a theme whose id you already have asks before replacing it.
- An imported theme (tokens only or with CSS) applies on probation: a "Keep this
  theme?" bar counts down 10 seconds and reverts automatically unless you press
  Keep, so CSS or colours that hide the UI can't stick. The bar can't be restyled by the CSS on trial: it
  lives in a shadow root on a host with `!important` inline styles, and uses
  plain system colours. (Another element drawn over it is the one thing that
  can still hide it; the countdown is the backstop.)
- Stored themes are validated again every time they load (`toTheme`):
  storage is untrusted too.
- Tokens a theme leaves out keep Dusk's values. A light theme should therefore
  set at least the surfaces, borders and text tokens.

## TUI layout

**Settings → Appearance → Layout: TUI** (also the "Toggle TUI layout" palette
command) sets `appearance.shell = 'tui'`, which the engine mirrors to
`data-shell="tui"` on `<html>` (see above) — colours and theme are unchanged,
only the layout. A folder of stylesheets, `src/ui/styles/tui/` (imported as
one, `index.css`), scoped entirely under `:root[data-shell='tui']`, draws
every region as a titled, bordered box on one shared canvas colour
(`--snowdrop-bg-chat`) using the stable `[data-snowdrop='…']` hooks and the
pane tokens above: monospace type, square-ish corners, an accent border on
the focused pane (`:focus-within`), and the same boxed treatment for
popovers, menus, tooltips and modals (`[role="dialog"]`, `[role="menu"]`,
`[role="tooltip"]`).

The pane row (`[data-snowdrop='pane-area']`) lays the rail, sidebar and chat
column out with one gap (`--snowdrop-tui-gap`) between and around them; no
pane carries its own margin. The sidebar is two stacked boxes, "chats"
(`[data-snowdrop='sidebar']`) and "you" (`[data-snowdrop='user-panel']`). The
chat column has its own inner grid: the chat header and message list read as
one titled box (the chat pane), the composer is a second box directly under
it, and members (or the in-conversation search panel) is a third, full-height
box to their right — `data-tui-flatten` (below) is what
lets those pieces reach that grid as direct items instead of nested boxes.
The rail becomes a plain text list of space names, messages render as one
line each in a fixed `time / author / text` grid (the one-line row layout,
`data-oneline` on the row) with zero gap between
rows — day and "new" dividers carry the rhythm instead — and unread counts
read `[3]` instead of a pill. A status line along the bottom
(`[data-snowdrop='status-line']`) shows, left to right, the current mode
(Vim Mode, when enabled), the open conversation, total unread and connection
state, built from the `status.items` slot; "? for keys" opens the
keyboard-shortcuts dialog.

Monospace glyphs are wider and taller than the sans stack at the same pixel
size, so `tui/tokens.css` also re-declares every `font-size-*` token (and
`line-height-message`/`line-height-ui`) with smaller bases — body/message
text around 13px, secondary and chrome text 10–12px, headings scaled up
modestly from there — so the shell reads as a dense terminal UI instead of a
size (or more) bigger than the standard one. Each still multiplies
`--snowdrop-font-scale` (Settings → Appearance → Font size still works, scaled
off its smaller TUI base) and `--snowdrop-tui-type-scale` (see
[../THEMING.md](../THEMING.md#tokens)): a theme or Custom CSS can set just
that one token on `:root` to make the whole TUI shell denser or roomier
without overriding every size. Every list row (the rail, sidebar rows,
members, menu items) shares one row height, `--snowdrop-tui-row`; every pane's
inner padding is `--snowdrop-tui-pad-y` by `--snowdrop-tui-pad-x`.

- Also in the TUI shell, `data-tui-flatten` on a handful of layout-only
  wrappers (ChatColumn's body/conversation/members slots, ConversationArea's
  wrapper, the inline search slot) makes them `display: contents`, so the
  message pane, composer, members panel and search panel become direct grid
  items of the chat column instead of nested boxes; `data-tui-bare` on the
  composer's inner wrappers drops their own fill/radius so the pane border is
  the only chrome. Neither is a style hook — they carry no themeable meaning
  of their own — so Custom CSS has no reason to target them.

- A pane title is `content: attr(data-pane-title)`; rail tiles carry `data-rail-label`.

## Security policy

Any request your CSS makes to a third party is a beacon: it tells that server
when you use Snowdrop, and attribute selectors or `unicode-range` can even leak
what's on screen. Snowdrop therefore guarantees that user-supplied CSS and
themes can't fetch anything, with two independent layers.

### 1. The sanitiser

`sanitizeUserCss` (`src/core/themes/sanitize.ts`) runs on Custom CSS and theme
CSS on import, on load and again inside the engine, whatever the caller did.

- The CSS is **tokenised once** (strings, comments, escapes, `url(` tokens,
  functions). That one token stream is used both to split the CSS into
  statements at `{`, `;` and `}` (outside strings, comments and parentheses, so
  the `;` in `url(data:…;base64,…)` doesn't split) and to judge each statement,
  so a `/*` inside a string can't hide anything.
- Names are compared decoded and lower-cased (`@\69mport`, `https\3a //`), and
  comments are dropped. Tricks like `@import/**/url()` or escaped letters
  therefore can't hide a reference.
- `@import` is **always removed**, whatever it imports, `data:` URLs included:
  the imported sheet is never sanitised, so nothing a user's CSS imports can be
  safe.
- A statement that contains `url(`, `src(`, `image-set(` (also
  `-webkit-image-set(`), `image(`, `cross-fade(` or `element(` is **removed**
  unless every target is inline (`data:` or `blob:`). Every string or `url(`
  token inside one of those functions is a target, so one inline candidate
  can't vouch for a remote one next to it. A `var()` inside them counts as
  remote, since the custom property could hold a URL (the property itself, a
  plain string, is harmless and stays). If the reference is in a block's
  prelude, the whole block goes. Surviving statements are emitted exactly as
  written.

For example:

```css
@import url('https://example.com/a.css'); /* removed */
@import 'data:text/css,a{color:red}'; /* removed: no @import is kept */
.a {
  color: red;
  background: url(https://example.com/p.png); /* this declaration removed */
}
.b {
  background: url(data:image/png;base64,AAAA); /* kept: inline */
}
@font-face {
  font-family: X;
  src: url(https://example.com/f.woff2); /* removed; the rest of the block stays */
}
.c {
  --u: 'https://example.com/p.png'; /* kept: a string fetches nothing */
  background: image-set(var(--u) 1x); /* removed: var() could be remote */
  mask-image: src('https://example.com/m.png'); /* removed */
}
```

The UI reports how many references were removed.

### 2. The Content-Security-Policy

Production builds carry a CSP meta tag (`devserver/csp.ts`, build only, since
the dev server needs inline scripts for hot reload):

```text
default-src 'self'; img-src 'self' data: blob:; media-src 'self' data: blob:;
font-src 'self' data:; style-src 'self' 'unsafe-inline';
script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; object-src 'none';
base-uri 'none'
```

Everything Snowdrop needs is same-origin, including signal-cli through the
`/signal-cli` proxy path, so even CSS that slipped past the sanitiser couldn't
load a remote font or image. `style-src 'unsafe-inline'` is required because
themes, plugin CSS and Custom CSS are inline `<style>` tags.
`'wasm-unsafe-eval'` only lets the voice-note MP3 encoder (WebAssembly) compile;
it doesn't allow `eval` or inline scripts.

The rest of the app keeps the same rule: fonts (Inter, JetBrains Mono) are
bundled with `@fontsource-variable`, emoji data is served from our own origin
(`devserver/emojibase.ts`) instead of the picker's default CDN, and link
previews are fetched by the desktop app's own guarded request (https only,
never a private address), not by the page, so the CSP stays closed to them.
They are on by default and can be turned off in Settings.
