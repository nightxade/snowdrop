# pywal template for Snowdrop

`snowdrop.json` makes [pywal](https://github.com/dylanaraps/pywal) write a Snowdrop theme, so the app follows your
wallpaper each time you run `wal`.

## Install

From this folder:

```sh
mkdir -p ~/.config/wal/templates ~/.config/snowdrop/themes
cp snowdrop.json ~/.config/wal/templates/
wal -i <your wallpaper>
ln -s ~/.cache/wal/snowdrop.json ~/.config/snowdrop/themes/pywal.json
```

Then select the theme **Pywal** once in Snowdrop, under Settings, Appearance.

## Notes

- Using light colours (`wal -l`)? pywal does not tell templates, so change `"kind": "dark"` to `"light"` in the copy in
  `~/.config/wal/templates/`.
- The file only holds colours. Snowdrop checks it like any imported theme.
