import { Check } from 'lucide-react';
import type { InputHTMLAttributes, ReactNode } from 'react';
import { useSoftDisabled } from './useSoftDisabled';
import styles from './FormControls.module.css';

export interface CheckboxProps extends Omit<
  InputHTMLAttributes<HTMLInputElement>,
  'type' | 'onChange'
> {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  /** Row content after the box; the whole row is the label. */
  children?: ReactNode;
}

export function Checkbox({
  checked,
  onCheckedChange,
  children,
  className,
  disabled,
  onFocus,
  onBlur,
  onClick,
  ...rest
}: CheckboxProps) {
  // A box that goes inert while it has focus (its row's person joined meanwhile) keeps focus.
  const soft = useSoftDisabled(disabled);
  return (
    <label className={[styles.checkRow, className].filter(Boolean).join(' ')}>
      <span className={styles.checkBox}>
        <input
          type="checkbox"
          className={styles.checkInput}
          checked={checked}
          disabled={soft.hard}
          {...(soft.soft ? { 'aria-disabled': true } : {})}
          onChange={(e) => {
            if (!soft.soft) onCheckedChange(e.target.checked);
          }}
          onClick={(event) => {
            if (soft.soft) event.preventDefault();
            onClick?.(event);
          }}
          onFocus={(event) => {
            soft.onFocus(event);
            onFocus?.(event);
          }}
          onBlur={(event) => {
            soft.onBlur(event);
            onBlur?.(event);
          }}
          {...rest}
        />
        <Check className={styles.checkMark} size={14} strokeWidth={3} aria-hidden />
      </span>
      {children}
    </label>
  );
}
