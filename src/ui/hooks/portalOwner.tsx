import { createContext, useContext } from 'react';

/**
 * Who a portalled surface (a menu, a popover, the emoji picker) belongs to, so that focus in it
 * counts as focus in its owner (a message row, say) even though it is rendered elsewhere in the
 * page. React context crosses portals, so the owner provides its id once and each surface
 * stamps it on its content (`usePortalOwnerAttrs`); `ownerOf` reads it back from an element.
 */
const OwnerContext = createContext<string | null>(null);
export const PortalOwnerProvider = OwnerContext.Provider;

const ATTR = 'data-portal-owner';

/** Attributes for the content of a portalled surface. */
export function usePortalOwnerAttrs(): { 'data-portal-owner'?: string } {
  const owner = useContext(OwnerContext);
  return owner === null ? {} : { [ATTR]: owner };
}

/** The owner a portalled surface holding `el` says it belongs to, if any. */
export function portalOwnerOf(el: Element | null): string | null {
  return el?.closest(`[${ATTR}]`)?.getAttribute(ATTR) ?? null;
}
