/**
 * The journey build's stand-in for the desktop's link preview fetcher
 * (`link_preview_fetch`, src-tauri/src/link_preview.rs): the web build has no
 * Rust side, so a journey that sends a preview gets this made-up page for the
 * reserved example domains (RFC 2606) and nothing for any other address. It
 * never asks the network. src/main.tsx loads it in the journey build only.
 */
import type { OutgoingLinkPreview } from '@/core/backend';

/** A valid 1x1 PNG. */
const IMAGE =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

const RESERVED = /(^|\.)example(\.com|\.org|\.net)?$/u;

export function journeyLinkPreviewFetch(
  url: string,
): Promise<OutgoingLinkPreview | undefined> {
  return Promise.resolve(madeUpPreview(url));
}

function madeUpPreview(url: string): OutgoingLinkPreview | undefined {
  const address = URL.parse(url);
  if (!address || !RESERVED.test(address.hostname)) return undefined;
  const page = address.pathname.split('/').filter(Boolean).pop() ?? 'home';
  const bytes = Uint8Array.from(atob(IMAGE), (c) => c.charCodeAt(0));
  const data = new Blob([bytes], { type: 'image/png' });
  return {
    url,
    title: `${page.charAt(0).toUpperCase()}${page.slice(1)} at ${address.hostname}`,
    description: 'A page made up for a journey',
    image: {
      contentType: 'image/png',
      data,
      previewUrl: URL.createObjectURL(data),
      width: 1,
      height: 1,
    },
  };
}
