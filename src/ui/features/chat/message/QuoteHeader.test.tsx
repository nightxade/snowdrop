import { cleanup, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { QuoteHeader } from './QuoteHeader';

let app: Snowdrop | undefined;
afterEach(async () => {
  cleanup();
  await app?.dispose();
  app = undefined;
});

describe('<QuoteHeader />', () => {
  it('never reveals a spoiler in the quoted text', async () => {
    app = await bootSnowdrop();
    renderWithSnowdrop(
      app,
      <QuoteHeader
        quote={{
          authorId: 'someone',
          sentAt: 1,
          text: 'the end: he dies',
          ranges: [{ start: 9, length: 7, style: 'spoiler' }],
        }}
        nameFor={() => ''}
        onJump={() => undefined}
      />,
    );
    expect(screen.getByText('the end: ▒▒▒▒')).toBeTruthy();
    expect(screen.queryByText(/he dies/u)).toBeNull();
    expect(screen.getByRole('button').getAttribute('aria-label')).not.toMatch(/he dies/u);
  });

  const reply = (
    <QuoteHeader
      quote={{ authorId: 'someone', sentAt: 1, text: 'the original', ranges: [] }}
      nameFor={() => ''}
      onJump={() => undefined}
    />
  );

  it("draws the curve from the reply's picture up to the quote when there are pictures", async () => {
    app = await bootSnowdrop();
    renderWithSnowdrop(app, reply);
    expect(document.querySelector('[data-quote-connector]')).not.toBeNull();
  });

  it('draws no curve when pictures are off: it would point at nothing', async () => {
    app = await bootSnowdrop();
    app.stores.settings.getState().update('appearance', { showAvatars: false });
    renderWithSnowdrop(app, reply);
    expect(document.querySelector('[data-quote-connector]')).toBeNull();
    expect(screen.getByText('the original')).toBeTruthy();
  });
});
