import type { ReactNode } from 'react';
import { RowStateContext, type RowState } from '../list/rowState';
import { MessageDialogs } from './MessageDialogs';

/** Gives message rows their shared state, and shows the dialogs they open. */
export function RowStateProvider({ value, children }: { value: RowState; children: ReactNode }) {
  return (
    <RowStateContext value={value}>
      {children}
      <MessageDialogs />
    </RowStateContext>
  );
}
