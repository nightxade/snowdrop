import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TooltipProvider } from '@/ui/primitives';
import { ConnectForm } from './ConnectForm';

afterEach(cleanup);

describe('ConnectForm', () => {
  it('reports a probe that rejects instead of staying on "Checking…"', async () => {
    const onConnect = vi.fn();
    render(
      <TooltipProvider>
        <ConnectForm
          defaultUrl="/signal-cli"
          onConnect={onConnect}
          probe={() => Promise.reject(new Error('chunk failed to load'))}
        />
      </TooltipProvider>,
    );
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Connect' }));
      await Promise.resolve();
    });
    expect((await screen.findByRole('alert')).textContent).toContain('chunk failed to load');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Connect' }).disabled).toBe(false);
    expect(onConnect).not.toHaveBeenCalled();
  });

  it('ignores a daemon answer for an address that was edited while it was checked', async () => {
    const onConnect = vi.fn();
    let answer: (probed: { ok: true; accounts: null }) => void = () => undefined;
    let seen: AbortSignal | undefined;
    render(
      <TooltipProvider>
        <ConnectForm
          defaultUrl="/signal-cli"
          onConnect={onConnect}
          probe={(_url, signal) => {
            seen = signal;
            return new Promise((resolve) => {
              answer = resolve;
            });
          }}
        />
      </TooltipProvider>,
    );
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Connect' }));
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: 'Checking…' })).toBeTruthy();
    fireEvent.change(screen.getByLabelText('Daemon address'), {
      target: { value: 'http://127.0.0.1:9090' },
    });
    expect(seen?.aborted).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Connect' }).disabled).toBe(false);
    await act(async () => {
      answer({ ok: true, accounts: null });
      await Promise.resolve();
    });
    expect(onConnect).not.toHaveBeenCalled();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Connect' }).disabled).toBe(false);
  });

  it('ignores a daemon answer that arrives after the form is gone', async () => {
    const onConnect = vi.fn();
    let answer: (probed: { ok: true; accounts: null }) => void = () => undefined;
    let seen: AbortSignal | undefined;
    const { unmount } = render(
      <TooltipProvider>
        <ConnectForm
          defaultUrl="/signal-cli"
          onConnect={onConnect}
          probe={(_url, signal) => {
            seen = signal;
            return new Promise((resolve) => {
              answer = resolve;
            });
          }}
        />
      </TooltipProvider>,
    );
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Connect' }));
      await Promise.resolve();
    });
    unmount();
    expect(seen?.aborted).toBe(true);
    await act(async () => {
      answer({ ok: true, accounts: null });
      await Promise.resolve();
    });
    expect(onConnect).not.toHaveBeenCalled();
  });
});
