# Keyboard: notes

The shortcut reference is [../KEYBOARD.md](../KEYBOARD.md). Dispatch and the Vim engine are described in
[ARCHITECTURE.md](ARCHITECTURE.md#keys-and-vim-mode).

- Default keybinds: `src/core/commands/defaults.ts`. `commands.test.ts` lists them again by hand: change the
  code, that test and the table in `../KEYBOARD.md` together.
- Core command ids: `CoreCommand`, `NavCommand`, `MessageCommand` in `core/commands`.
- `.` after a count inside an operator (`d3w`, then `2.`) multiplies instead of replacing the count.
- Why keys behave as they do (focus, Esc, confirms): [../DECISIONS.md](../DECISIONS.md).
