import { useEffect, useRef, useState } from 'react';
import { Button } from '@/ui/primitives';
import styles from './probation.module.css';

/** Styles that could hide everything apply on probation: this long to keep them. */
export const PROBATION_SECONDS = 10;

export type RevertCause = 'revert' | 'timeout' | 'leave';

interface Running<T> {
  data: T;
  secondsLeft: number;
}

/**
 * Something applied on probation (T2, T-series Custom CSS): it stays only on Keep. The countdown
 * reverts with no click, so even styles that hide the bar can't stick, and leaving the page (another
 * settings page, a search, closing Settings) counts as not keeping it. `begin` starts or restarts the
 * countdown; `data` is whatever `onRevert` needs to put things back.
 */
export function useProbation<T>(onRevert: (data: T, cause: RevertCause) => void) {
  const [running, setRunning] = useState<Running<T> | null>(null);
  const revertRef = useRef(onRevert);
  useEffect(() => {
    revertRef.current = onRevert;
  });
  // The live trial for the unmount cleanup, which only sees the first render's closure.
  const pending = useRef<Running<T> | null>(null);
  useEffect(() => {
    pending.current = running;
  }, [running]);

  useEffect(() => {
    if (!running) return;
    const timer = setTimeout(() => {
      if (running.secondsLeft <= 1) {
        pending.current = null;
        setRunning(null);
        revertRef.current(running.data, 'timeout');
      } else setRunning({ ...running, secondsLeft: running.secondsLeft - 1 });
    }, 1000);
    return () => {
      clearTimeout(timer);
    };
  }, [running]);

  useEffect(
    () => () => {
      if (pending.current) revertRef.current(pending.current.data, 'leave');
    },
    [],
  );

  return {
    running,
    /** What is on probation right now, if anything (readable in a cleanup or a stale closure). */
    current: (): T | null => pending.current?.data ?? null,
    begin: (data: T) => {
      pending.current = { data, secondsLeft: PROBATION_SECONDS };
      setRunning({ data, secondsLeft: PROBATION_SECONDS });
    },
    /** The user kept it, or it was settled some other way: no revert. */
    end: () => {
      pending.current = null;
      setRunning(null);
    },
    /** The user's Revert: reverts now. */
    revert: () => {
      const current = pending.current;
      pending.current = null;
      setRunning(null);
      if (current) revertRef.current(current.data, 'revert');
    },
  };
}

/** The bar over the page: a question, the countdown, Keep and Revert. */
export function ProbationBar({
  question,
  secondsLeft,
  onKeep,
  onRevert,
}: {
  question: string;
  secondsLeft: number;
  onKeep: () => void;
  onRevert: () => void;
}) {
  return (
    <div className={styles.bar} role="alertdialog" aria-label={question}>
      <span>
        {question} Reverting in {secondsLeft}s
      </span>
      <Button size="sm" variant="primary" data-autofocus onClick={onKeep}>
        Keep
      </Button>
      <Button size="sm" variant="secondary" onClick={onRevert}>
        Revert
      </Button>
    </div>
  );
}
