import { cleanup, render, screen } from '@testing-library/react';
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
