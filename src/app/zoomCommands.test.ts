import { describe, expect, it } from 'vitest';
import { CommandRegistry, CoreCommand } from '@/core/commands';
import { createStores, stepZoomSetting } from '@/core/stores';
import { registerZoomCommands } from './zoomCommands';

function setup(zoom = 1) {
  const stores = createStores();
  stores.settings.getState().update('appearance', { zoom });
  const commands = new CommandRegistry();
  registerZoomCommands(commands, stores);
  const zoomNow = () => stores.settings.getState().appearance.zoom;
  return { stores, commands, zoomNow };
}

describe('zoom commands', () => {
  it('are global, work in text fields and are in the palette', () => {
    const { commands } = setup();
    for (const id of [CoreCommand.ZoomIn, CoreCommand.ZoomOut, CoreCommand.ZoomReset]) {
      const c = commands.get(id);
      expect(c?.global).toBe(true);
      expect(c?.allowInInputs).toBe(true);
      expect(c?.hidden).toBeFalsy();
      expect(c?.category).toBe('View');
    }
    expect(commands.get(CoreCommand.ZoomIn)?.aliases).toEqual(['Mod++', 'Mod+Shift++']);
  });

  it('step one zoom level at a time and reset to 100%', async () => {
    const { commands, zoomNow } = setup();
    await commands.execute(CoreCommand.ZoomIn);
    expect(zoomNow()).toBe(1.1);
    await commands.execute(CoreCommand.ZoomIn);
    expect(zoomNow()).toBe(1.25);
    await commands.execute(CoreCommand.ZoomOut);
    await commands.execute(CoreCommand.ZoomOut);
    await commands.execute(CoreCommand.ZoomOut);
    expect(zoomNow()).toBe(0.9);
    await commands.execute(CoreCommand.ZoomReset);
    expect(zoomNow()).toBe(1);
  });

  it('step from the nearest step when the stored zoom is between two', async () => {
    const { commands, zoomNow } = setup(0.95);
    await commands.execute(CoreCommand.ZoomIn);
    expect(zoomNow()).toBe(1);
  });

  it('flash the level reached, also at the end of the range', () => {
    const { stores } = setup(2);
    stepZoomSetting(stores, 1);
    expect(stores.settings.getState().appearance.zoom).toBe(2);
    expect(stores.ui.getState().zoomNotice?.percent).toBe(200);
    stepZoomSetting(stores, 0);
    expect(stores.ui.getState().zoomNotice?.percent).toBe(100);
  });
});
