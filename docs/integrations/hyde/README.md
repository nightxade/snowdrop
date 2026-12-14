# HyDE wallbash template for Snowdrop

`snowdrop.dcol` makes HyDE's wallbash write a Snowdrop theme, `themes/wallbash.json`, in Snowdrop's
config folder (`${XDG_CONFIG_HOME}/snowdrop/`, usually `~/.config/snowdrop/`). Snowdrop watches that
folder, so the look follows your wallpaper as soon as wallbash regenerates the file.

## Install

1. Copy `snowdrop.dcol` into `~/.config/hyde/wallbash/always/`.
2. In Snowdrop, open Settings, Appearance, and select the theme **Wallbash** once.

That is all. No script runs: the template only writes a JSON file, which Snowdrop validates like any
imported theme. `kind` follows wallbash's `<wallbash_mode>` (dark or light).

## Notes

- Snowdrop derives accent text, font scale, zoom and saturation itself, so the template never sets
  them. If a palette has a low-contrast accent, the engine adjusts the accent text for readability.
- If `themes/wallbash.json` is deleted while selected, Snowdrop falls back to Dusk and says so.
- A broken file keeps the previous look and shows a dismissible notice naming the file.
- The theme is plain text and holds no personal data. The test
  `src/app/configTier/hydeTemplate.test.ts` renders this template with sample palettes.
