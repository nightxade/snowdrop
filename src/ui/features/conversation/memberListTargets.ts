const LIST = '[data-snowdrop="members"]';

/** A member's row button in the member list, when it is on the page. */
export function memberRowButton(id: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`${LIST} [data-member-id="${CSS.escape(id)}"]`);
}

/** The first control (Approve, Revoke) of a join request's or invite's row, when there is one on the page. */
export function pendingRowControl(id: string): HTMLElement | null {
  return (
    document
      .querySelector(`${LIST} [data-pending-id="${CSS.escape(id)}"]`)
      ?.querySelector<HTMLElement>('button:not([disabled])') ?? null
  );
}

/** The member list's own tab stop. */
export function memberListTabStop(): HTMLElement | null {
  return document.querySelector<HTMLElement>(`${LIST} [data-roving-item][tabindex="0"]`);
}
