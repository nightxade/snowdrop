/**
 * A file or a link dropped on the window outside a drop zone does nothing.
 *
 * Left alone, the webview's default for such a drop is to navigate to it: a
 * file would replace the app with the file, a link with a web page (the
 * desktop shell refuses that too, `navigation.rs`, but the page shouldn't
 * ask). Drop zones (the conversation's file drop, the rail and the sidebar's
 * conversation moves) handle their events first and call `preventDefault`;
 * this listener sits on the document, so it only sees what nothing took.
 */

const URL_TYPES = ['text/uri-list', 'text/x-moz-url'];

/** Text fields take a dropped link as text themselves: leave those alone. */
function isEditable(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('input, textarea, [contenteditable]') !== null;
}

/** Installs the guard; returns the function that removes it. */
export function blockStrayDrops(doc: Document = document): () => void {
  const guard = (e: Event) => {
    if (e.defaultPrevented) return;
    const transfer = (e as DragEvent).dataTransfer;
    const types = [...(transfer?.types ?? [])];
    const files = types.includes('Files');
    const link = types.some((t) => URL_TYPES.includes(t)) && !isEditable(e.target);
    if (!files && !link) return;
    e.preventDefault();
    // Over nothing that takes it: say so, so the cursor shows no drop.
    if (e.type === 'dragover' && transfer) transfer.dropEffect = 'none';
  };
  doc.addEventListener('dragover', guard);
  doc.addEventListener('drop', guard);
  return () => {
    doc.removeEventListener('dragover', guard);
    doc.removeEventListener('drop', guard);
  };
}
