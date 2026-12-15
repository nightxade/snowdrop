/** The zoom commands (Ctrl+=, Ctrl+-, Ctrl+0): one zoom level at a time, with the level flashed. */
import {
  type CommandRegistry,
  CoreCommand,
  DEFAULT_KEYBINDS,
  ZOOM_IN_ALIASES,
} from '@/core/commands';
import { stepZoomSetting, type Stores } from '@/core/stores';

export function registerZoomCommands(commands: CommandRegistry, stores: Stores): void {
  const entries = [
    [CoreCommand.ZoomIn, 'Zoom in', 1],
    [CoreCommand.ZoomOut, 'Zoom out', -1],
    [CoreCommand.ZoomReset, 'Reset zoom to 100%', 0],
  ] as const;
  for (const [id, title, direction] of entries) {
    commands.register({
      id,
      title,
      category: 'View',
      keybind: DEFAULT_KEYBINDS[id],
      ...(id === CoreCommand.ZoomIn ? { aliases: ZOOM_IN_ALIASES } : {}),
      allowInInputs: true,
      global: true,
      run: () => {
        stepZoomSetting(stores, direction);
      },
    });
  }
}
