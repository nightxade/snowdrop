import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { IconButton } from './IconButton';
import { TooltipProvider } from './Tooltip';

afterEach(cleanup);

const button = (props: { active?: boolean; labelSaysState?: boolean }) =>
  render(
    <TooltipProvider>
      <IconButton label="Search" icon={<span />} {...props} />
    </TooltipProvider>,
  );

describe('IconButton', () => {
  it('sets aria-pressed from `active`', () => {
    button({ active: true });
    expect(screen.getByRole('button', { name: 'Search' }).getAttribute('aria-pressed')).toBe(
      'true',
    );
  });

  it('leaves aria-pressed off when the label already says the state, still marking it active', () => {
    button({ active: true, labelSaysState: true });
    const b = screen.getByRole('button', { name: 'Search' });
    expect(b.hasAttribute('aria-pressed')).toBe(false);
    expect(b.hasAttribute('data-active')).toBe(true);
  });
});
