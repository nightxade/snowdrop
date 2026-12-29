import { useMemo, useRef, useState, type KeyboardEvent, type TextareaHTMLAttributes } from 'react';
import styles from './CodeEditor.module.css';

export interface CodeEditorProps extends Omit<
  TextareaHTMLAttributes<HTMLTextAreaElement>,
  'value' | 'onChange'
> {
  value: string;
  onValueChange: (value: string) => void;
  /** Accessible name. */
  label: string;
}

const INDENT = '  ';

const MODIFIERS: ReadonlySet<string> = new Set(['Shift', 'Control', 'Alt', 'Meta']);

/** Inserts through the editing pipeline so Ctrl+Z undoes it like typing. */
function insert(el: HTMLTextAreaElement, text: string): void {
  let done: boolean;
  try {
    // Deprecated, but still the only way to keep native undo for textareas.
    // eslint-disable-next-line @typescript-eslint/no-deprecated
    done = document.execCommand('insertText', false, text);
  } catch {
    done = false;
  }
  if (!done) el.setRangeText(text, el.selectionStart, el.selectionEnd, 'end');
}

/** "1\n2\n3…" for the gutter: one text node, so a huge paste doesn't build a span per line. */
function lineNumbers(text: string): string {
  let count = 1;
  for (let at = text.indexOf('\n'); at !== -1; at = text.indexOf('\n', at + 1)) count++;
  let out = '1';
  for (let i = 2; i <= count; i++) out += `\n${i}`;
  return out;
}

/**
 * Monospace textarea with a line-number gutter. Tab indents (two spaces),
 * Shift+Tab outdents the current line. The first Escape releases Tab for one
 * press (so keyboard users can always leave the field) without closing the
 * dialog around it; a second Escape does.
 */
export function CodeEditor({ value, onValueChange, label, className, ...rest }: CodeEditorProps) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const gutter = useRef<HTMLDivElement>(null);
  const [released, setReleased] = useState(false);
  const numbers = useMemo(() => lineNumbers(value), [value]);

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    const el = e.currentTarget;
    if (e.key === 'Escape') {
      setReleased(true);
      return;
    }
    if (e.key !== 'Tab' || released || e.ctrlKey || e.metaKey || e.altKey) {
      // Held for the next key, as for Shift+Tab: not a key of its own.
      if (e.key !== 'Tab' && !MODIFIERS.has(e.key)) setReleased(false);
      return;
    }
    e.preventDefault();
    if (!e.shiftKey) {
      insert(el, INDENT);
    } else {
      const start = el.value.lastIndexOf('\n', el.selectionStart - 1) + 1;
      if (el.value.startsWith(INDENT, start)) {
        const caret = el.selectionStart;
        el.setSelectionRange(start, start + INDENT.length);
        insert(el, '');
        const next = Math.max(start, caret - INDENT.length);
        el.setSelectionRange(next, next);
      }
    }
    onValueChange(el.value);
  };

  return (
    <div className={[styles.editor, className].filter(Boolean).join(' ')}>
      <div ref={gutter} className={styles.gutter} aria-hidden>
        {numbers}
      </div>
      <textarea
        ref={ref}
        className={styles.area}
        value={value}
        aria-label={label}
        // The first Escape releases Tab (and must not close a surrounding
        // dialog); once released, Escape behaves normally.
        data-owns-escape={released ? undefined : ''}
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        wrap="off"
        onChange={(e) => {
          onValueChange(e.target.value);
        }}
        onKeyDown={onKeyDown}
        onBlur={() => {
          setReleased(false);
        }}
        onScroll={(e) => {
          if (gutter.current) gutter.current.scrollTop = e.currentTarget.scrollTop;
        }}
        {...rest}
      />
    </div>
  );
}
