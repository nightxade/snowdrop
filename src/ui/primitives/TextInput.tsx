import { useId, type InputHTMLAttributes, type ReactNode, type Ref } from 'react';
import styles from './TextInput.module.css';

export interface TextInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'size'> {
  label?: ReactNode;
  hint?: ReactNode;
  error?: ReactNode;
  /** Leading adornment (icon). */
  leading?: ReactNode;
  /** Trailing adornment (clear button…). */
  trailing?: ReactNode;
  size?: 'sm' | 'md';
  /**
   * The field's form is working. The field stays as it is, focus included (WebKit drops focus to
   * the page when the focused field becomes `disabled`), and takes no typing: `readOnly` and
   * `aria-busy`, not `disabled`.
   */
  busy?: boolean;
  ref?: Ref<HTMLInputElement> | undefined;
}

export function TextInput({
  label,
  hint,
  error,
  leading,
  trailing,
  size = 'md',
  busy = false,
  id,
  className,
  ref,
  ...rest
}: TextInputProps) {
  const autoId = useId();
  const inputId = id ?? autoId;
  const hintId = `${inputId}-hint`;
  const describedBy = error || hint ? hintId : undefined;
  return (
    <div className={[styles.root, className].filter(Boolean).join(' ')}>
      {label && (
        <label className={styles.label} htmlFor={inputId}>
          {label}
        </label>
      )}
      <div
        className={styles.field}
        data-size={size}
        data-invalid={error ? '' : undefined}
        data-busy={busy ? '' : undefined}
      >
        {leading && (
          <span className={styles.adornment} aria-hidden>
            {leading}
          </span>
        )}
        <input
          ref={ref}
          id={inputId}
          className={styles.input}
          aria-invalid={error ? true : undefined}
          aria-describedby={describedBy}
          aria-busy={busy ? true : undefined}
          {...rest}
          readOnly={busy || rest.readOnly}
        />
        {trailing}
      </div>
      {(error ?? hint) && (
        <p id={hintId} className={styles.hint} data-error={error ? '' : undefined}>
          {error ?? hint}
        </p>
      )}
    </div>
  );
}
