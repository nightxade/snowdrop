import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import { Lightbox, type LightboxItem } from './Lightbox';
import { TooltipProvider } from './Tooltip';

afterEach(cleanup);

const items: LightboxItem[] = [
  { src: 'blob:a', kind: 'video', alt: 'clip' },
  { src: 'blob:b', kind: 'image', alt: 'photo' },
  { src: 'blob:c', kind: 'image', alt: 'other' },
];

function show(onIndexChange = vi.fn()) {
  render(
    <TooltipProvider>
      <Lightbox items={items} index={0} onIndexChange={onIndexChange} open onOpenChange={vi.fn()} />
    </TooltipProvider>,
  );
  return onIndexChange;
}

describe('Lightbox arrow keys', () => {
  it('steps between items from the viewer itself', () => {
    const onIndexChange = show();
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'ArrowRight' });
    expect(onIndexChange).toHaveBeenCalledWith(1);
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'ArrowLeft' });
    expect(onIndexChange).toHaveBeenLastCalledWith(2);
  });

  it("leaves Left and Right to a focused video's seeking", () => {
    const onIndexChange = show();
    const video = document.querySelector('video')!;
    const event = new KeyboardEvent('keydown', {
      key: 'ArrowRight',
      bubbles: true,
      cancelable: true,
    });
    video.dispatchEvent(event);
    expect(onIndexChange).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it('still steps when the focus is on a button in the viewer', () => {
    const onIndexChange = show();
    fireEvent.keyDown(screen.getByRole('button', { name: 'Close' }), { key: 'ArrowRight' });
    expect(onIndexChange).toHaveBeenCalledWith(1);
  });

  it('gives a video its size before it has loaded, and keeps it', () => {
    render(
      <TooltipProvider>
        <Lightbox
          items={[{ src: 'blob:v', kind: 'video', alt: 'clip', width: 720, height: 1280 }]}
          index={0}
          onIndexChange={vi.fn()}
          open
          onOpenChange={vi.fn()}
        />
      </TooltipProvider>,
    );
    const video = document.querySelector('video')!;
    expect(screen.getByText('Loading video…')).toBeTruthy();
    expect([video.style.width, video.style.height]).toEqual(['720px', '1280px']);
    Object.defineProperty(video, 'videoWidth', { value: 720 });
    Object.defineProperty(video, 'videoHeight', { value: 1280 });
    fireEvent.loadedData(video);
    expect([video.style.width, video.style.height]).toEqual(['720px', '1280px']);
    expect(screen.queryByText('Loading video…')).toBeNull();
  });

  it('fits a video bigger than the viewer into it, in its own shape', () => {
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1000);
    vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
    render(
      <TooltipProvider>
        <Lightbox
          items={[{ src: 'blob:v', kind: 'video', alt: 'clip', width: 1080, height: 1920 }]}
          index={0}
          onIndexChange={vi.fn()}
          open
          onOpenChange={vi.fn()}
        />
      </TooltipProvider>,
    );
    const { width, height } = document.querySelector('video')!.style;
    expect([width, height]).toEqual(['337.5px', '600px']);
  });

  it('shows a video of unknown size only once its size is known', () => {
    show();
    const video = document.querySelector('video')!;
    expect(video.style.visibility).toBe('hidden');
    Object.defineProperty(video, 'videoWidth', { value: 640 });
    Object.defineProperty(video, 'videoHeight', { value: 360 });
    fireEvent.loadedData(video);
    expect(video.style.visibility).toBe('');
    expect([video.style.width, video.style.height]).toEqual(['640px', '360px']);
  });

  it('has no axe violations', async () => {
    show();
    expect((await axe(screen.getByRole('dialog'))).violations.map((v) => v.id)).toEqual([]);
  }, 30_000);
});
