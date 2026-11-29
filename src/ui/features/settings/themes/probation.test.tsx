/**
 * The trial bar can't be restyled by the CSS on trial (T19): it renders in a shadow root on a host
 * whose inline style pins every property that could hide, move or recolour it, all `!important`.
 */
import { cleanup, fireEvent, render, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HOST_STYLE, ProbationBar, shadowMode } from './probation';

afterEach(cleanup);

function renderBar(onKeep = vi.fn(), onRevert = vi.fn()) {
  const { container } = render(
    <ProbationBar
      question="Keep these styles?"
      secondsLeft={7}
      onKeep={onKeep}
      onRevert={onRevert}
    />,
  );
  const host = container.querySelector<HTMLElement>('[data-probation-host]');
  if (!host) throw new Error('no host');
  return { container, host, onKeep, onRevert };
}

describe('ProbationBar', () => {
  it('renders the bar inside a shadow root, not in the page', () => {
    const { host, container } = renderBar();
    expect(host.shadowRoot).not.toBeNull();
    expect(within(container).queryByRole('alertdialog')).toBeNull();
    expect(container.querySelector('button')).toBeNull();
    const bar = within(host.shadowRoot as unknown as HTMLElement);
    expect(bar.getByRole('alertdialog', { name: 'Keep these styles?' })).toBeTruthy();
    expect(bar.getByText('Keep these styles? Reverting in 7s')).toBeTruthy();
    expect(host.shadowRoot?.querySelector('style')?.textContent).toContain('.bar');
  });

  it('pins the properties that matter inline with !important', () => {
    const { host } = renderBar();
    const pinned = (name: string) => [
      host.style.getPropertyValue(name),
      host.style.getPropertyPriority(name),
    ];
    for (const name of [
      'position',
      'top',
      'left',
      'z-index',
      'display',
      'visibility',
      'opacity',
      'transform',
      'filter',
      'clip-path',
      'pointer-events',
      'font-size',
      'color',
      'content-visibility',
    ])
      expect(
        HOST_STYLE.some(([n]) => n === name),
        name,
      ).toBe(true);
    expect(pinned('position')).toEqual(['fixed', 'important']);
    expect(pinned('z-index')).toEqual(['2147483647', 'important']);
    expect(pinned('display')).toEqual(['block', 'important']);
    expect(pinned('visibility')).toEqual(['visible', 'important']);
    expect(pinned('opacity')).toEqual(['1', 'important']);
    expect(pinned('pointer-events')).toEqual(['auto', 'important']);
    expect(pinned('clip-path')).toEqual(['none', 'important']);
    expect(pinned('filter')).toEqual(['none', 'important']);
    // Every declaration the DOM implementation keeps (happy-dom drops a few modern values) is important.
    for (const [name] of HOST_STYLE)
      if (host.style.getPropertyValue(name) !== '')
        expect(host.style.getPropertyPriority(name), name).toBe('important');
  });

  it('keeps Keep and Revert working', () => {
    const { host, onKeep, onRevert } = renderBar();
    const bar = within(host.shadowRoot as unknown as HTMLElement);
    fireEvent.click(bar.getByRole('button', { name: 'Keep' }));
    expect(onKeep).toHaveBeenCalledTimes(1);
    expect(onRevert).not.toHaveBeenCalled();
    fireEvent.click(bar.getByRole('button', { name: 'Revert' }));
    expect(onRevert).toHaveBeenCalledTimes(1);
  });

  it('is closed in the real app and open where something has to look inside', () => {
    expect(shadowMode({ PROD: true, MODE: 'production' })).toBe('closed');
    expect(shadowMode({ PROD: true, MODE: 'journey' })).toBe('open');
    expect(shadowMode({ PROD: false, MODE: 'development' })).toBe('open');
    expect(shadowMode({ PROD: false, MODE: 'test' })).toBe('open');
  });
});
