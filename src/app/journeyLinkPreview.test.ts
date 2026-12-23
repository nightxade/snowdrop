import { afterEach, describe, expect, it, vi } from 'vitest';
import { createSnowdrop } from './createSnowdrop';
import { journeyLinkPreviewFetch } from './journeyLinkPreview';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('journeyLinkPreviewFetch', () => {
  it('makes a preview for a reserved example address without asking the network', async () => {
    const network = vi.spyOn(globalThis, 'fetch');
    URL.createObjectURL = vi.fn(() => 'blob:preview');
    const preview = await journeyLinkPreviewFetch('https://journey.example.com/story');
    expect(preview).toMatchObject({
      url: 'https://journey.example.com/story',
      title: 'Story at journey.example.com',
      description: 'A page made up for a journey',
      image: { contentType: 'image/png', previewUrl: 'blob:preview' },
    });
    expect(preview?.image?.data.size).toBeGreaterThan(0);
    expect(network).not.toHaveBeenCalled();
  });

  it('has nothing to show for any other address', async () => {
    await expect(journeyLinkPreviewFetch('https://signal.org/')).resolves.toBeUndefined();
  });

  it('is what the app offers when a boot passes it, and the browser build offers none otherwise', () => {
    const options = { linkPreviewFetch: journeyLinkPreviewFetch };
    expect(createSnowdrop(options).linkPreviewFetch).toBe(journeyLinkPreviewFetch);
    expect(createSnowdrop().linkPreviewFetch).toBeNull();
  });
});
