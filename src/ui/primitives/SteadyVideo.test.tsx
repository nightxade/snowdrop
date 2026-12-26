import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SteadyVideo } from './SteadyVideo';

afterEach(cleanup);

const video = () => {
  const el = document.querySelector('video');
  if (!el) throw new Error('no video');
  return el;
};

/** The element fails, `at` seconds in. */
function fail(at = 0) {
  Object.defineProperty(video(), 'currentTime', { value: at, configurable: true, writable: true });
  fireEvent.error(video());
}

describe('SteadyVideo', () => {
  it('loads the same file again in a new element when the engine fails on it', () => {
    const onError = vi.fn();
    render(<SteadyVideo src="blob:a" onError={onError} />);
    const first = video();
    fail();
    expect(video()).not.toBe(first);
    expect(video().getAttribute('src')).toBe('blob:a');
    expect(onError).not.toHaveBeenCalled();
  });

  it('gives up on a file that keeps failing, once', () => {
    const onError = vi.fn();
    render(<SteadyVideo src="blob:a" onError={onError} />);
    for (let i = 0; i < 4; i++) fail();
    expect(onError).toHaveBeenCalledTimes(1);
  });

  it('starts over for another file', () => {
    const onError = vi.fn();
    const { rerender } = render(<SteadyVideo src="blob:a" onError={onError} />);
    for (let i = 0; i < 3; i++) fail();
    rerender(<SteadyVideo src="blob:b" onError={onError} />);
    for (let i = 0; i < 3; i++) fail();
    expect(onError).not.toHaveBeenCalled();
  });

  it('goes on from where it was when it fails part way', () => {
    render(<SteadyVideo src="blob:a" />);
    fail(42);
    expect(video().currentTime).toBe(0);
    fireEvent.loadedMetadata(video());
    expect(video().currentTime).toBe(42);
  });

  it('counts only failures at one place: seeking around a long video does not use up the tries', () => {
    const onError = vi.fn();
    render(<SteadyVideo src="blob:a" onError={onError} />);
    for (let i = 1; i <= 8; i++) fail(i * 10);
    expect(onError).not.toHaveBeenCalled();
  });

  it('says it is loading until there is a picture', () => {
    const onPicture = vi.fn();
    render(<SteadyVideo src="blob:a" onPicture={onPicture} />);
    expect(video().dataset.loading).toBe('');
    fireEvent.loadedData(video());
    expect(video().dataset.loading).toBeUndefined();
    expect(onPicture).toHaveBeenCalledTimes(1);
  });
});
