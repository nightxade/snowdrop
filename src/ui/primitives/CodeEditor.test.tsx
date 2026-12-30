import { cleanup, createEvent, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { CodeEditor } from './CodeEditor';

afterEach(cleanup);

const gutter = (container: HTMLElement) => container.querySelector('[aria-hidden]')!;

describe('CodeEditor line numbers', () => {
  it('number every line, in a single text node however long the text is', () => {
    const { container, rerender } = render(
      <CodeEditor label="Code" value={'a\nb\nc'} onValueChange={() => undefined} />,
    );
    expect(gutter(container).textContent).toBe('1\n2\n3');
    expect(gutter(container).childNodes).toHaveLength(1);
    rerender(
      <CodeEditor label="Code" value={'x\n'.repeat(50_000)} onValueChange={() => undefined} />,
    );
    expect(gutter(container).childNodes).toHaveLength(1);
    expect(gutter(container).textContent.endsWith('\n50001')).toBe(true);
    expect(screen.getByLabelText('Code')).toBeTruthy();
  });

  it('counts an empty editor as one line', () => {
    const { container } = render(
      <CodeEditor label="Code" value="" onValueChange={() => undefined} />,
    );
    expect(gutter(container).textContent).toBe('1');
  });
});

describe('CodeEditor Tab', () => {
  /** Whether the editor kept the key to itself; `false` moves the focus on. */
  const takes = (field: HTMLElement, init: KeyboardEventInit) => {
    const event = createEvent.keyDown(field, init);
    fireEvent(field, event);
    return event.defaultPrevented;
  };
  const field = () => {
    render(<CodeEditor label="Code" value="a" onValueChange={() => undefined} />);
    return screen.getByLabelText('Code');
  };

  it('leaves the field after Escape, forwards and backwards', () => {
    const code = field();
    expect(takes(code, { key: 'Tab' })).toBe(true);
    takes(code, { key: 'Escape' });
    expect(takes(code, { key: 'Tab' })).toBe(false);
    takes(code, { key: 'Escape' });
    // A keyboard sends the Shift of Shift+Tab as a key of its own.
    takes(code, { key: 'Shift', shiftKey: true });
    expect(takes(code, { key: 'Tab', shiftKey: true })).toBe(false);
  });

  it('indents again once something was typed after Escape', () => {
    const code = field();
    takes(code, { key: 'Escape' });
    takes(code, { key: 'b' });
    expect(takes(code, { key: 'Tab' })).toBe(true);
  });
});
