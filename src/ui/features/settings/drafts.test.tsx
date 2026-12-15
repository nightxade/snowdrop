import { act, cleanup, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { useDiscardDrafts, useSettingsDraft } from './drafts';

let app: Snowdrop;
afterEach(async () => {
  cleanup();
  await app.dispose();
});

function Probe() {
  const [text, setText] = useSettingsDraft('probe.text', 'saved');
  const discard = useDiscardDrafts(['probe.text']);
  return (
    <>
      <output>{text}</output>
      <button
        onClick={() => {
          setText((t) => `${t}!`);
        }}
      >
        edit
      </button>
      <button
        onClick={() => {
          discard();
        }}
      >
        discard
      </button>
    </>
  );
}

it('keeps an edit when the page unmounts and comes back, until it is discarded', async () => {
  app = await bootSnowdrop();
  const first = renderWithSnowdrop(app, <Probe />);
  act(() => {
    screen.getByText('edit').click();
  });
  expect(screen.getByRole('status').textContent).toBe('saved!');
  first.unmount();
  renderWithSnowdrop(app, <Probe />);
  expect(screen.getByRole('status').textContent).toBe('saved!');
  act(() => {
    screen.getByText('discard').click();
  });
  expect(screen.getByRole('status').textContent).toBe('saved');
});

it('does not share drafts between apps', async () => {
  app = await bootSnowdrop();
  renderWithSnowdrop(app, <Probe />);
  act(() => {
    screen.getByText('edit').click();
  });
  cleanup();
  const other = await bootSnowdrop();
  try {
    renderWithSnowdrop(other, <Probe />);
    expect(screen.getByRole('status').textContent).toBe('saved');
  } finally {
    cleanup();
    await other.dispose();
  }
});
