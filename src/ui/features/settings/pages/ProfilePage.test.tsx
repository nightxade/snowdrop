import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { FeatureStore } from '@/core/backend/features';
import { FakeIO, installFakeIO } from '@/test/fakeIntersectionObserver';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import type * as AvatarLib from '@/ui/lib/avatarImage';
import { ProfilePage } from './ProfilePage';

const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

vi.mock('@/ui/lib/avatarImage', async (importOriginal) => ({
  ...(await importOriginal<typeof AvatarLib>()),
  prepareAvatar: vi.fn(() => Promise.resolve({ contentType: 'image/jpeg', base64: 'AAAA' })),
}));

let snowdrop: Snowdrop | null = null;

beforeEach(async () => {
  snowdrop = await bootSnowdrop();
});

afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
  vi.restoreAllMocks();
});

const input = (name: string) => screen.getByRole<HTMLInputElement>('textbox', { name });
const save = () => screen.getByRole<HTMLButtonElement>('button', { name: /^Sav/u });
/** The bar that holds Save and Discard; only there while there is something to save. */
const unsavedBar = () => screen.queryByRole('region', { name: 'Unsaved changes' });
const self = () => snowdrop!.stores.session.getState().self!;
const type = (name: string, value: string) => {
  act(() => {
    fireEvent.change(input(name), { target: { value } });
  });
};

function open() {
  const view = renderWithSnowdrop(snowdrop!, <ProfilePage />);
  return view;
}

describe('Settings → Profile editor', () => {
  it('shows the current profile in editable fields, with no "use your phone" text', () => {
    open();
    expect(input('First name').value).toBe(self().profileGivenName ?? self().profileName);
    expect(input('Last name').value).toBe(self().profileFamilyName ?? '');
    expect(input('About').value).toBe(self().about ?? '');
    expect(screen.queryByText(/on your phone; Snowdrop picks/iu)).toBeNull();
    expect(unsavedBar()).toBeNull();
  });

  it('enables Save only for a real change, and needs a first name', () => {
    open();
    expect(unsavedBar()).toBeNull();
    type('About', 'Out for a walk');
    expect(save().disabled).toBe(false);
    type('First name', '   ');
    expect(save().disabled).toBe(true);
    expect(screen.getByText('A first name is required.')).toBeTruthy();
    type('First name', 'Ada');
    expect(save().disabled).toBe(false);
  });

  it('saves the trimmed values, shows them at once and says so', async () => {
    const spy = vi.spyOn(snowdrop!.sync, 'updateProfile');
    open();
    type('First name', ' Ada ');
    type('Last name', 'Lovelace');
    type('About', 'Out for a walk');
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(spy.mock.calls[0]![0]).toMatchObject({
      givenName: 'Ada',
      familyName: 'Lovelace',
      about: 'Out for a walk',
    });
    await waitFor(() => {
      expect(screen.getByRole('status').textContent).toBe('Saved.');
    });
    expect(self()).toMatchObject({ profileName: 'Ada Lovelace', about: 'Out for a walk' });
    expect(unsavedBar()).toBeNull();
  });

  it('shows a saving state and locks the form while the save runs', async () => {
    let finish!: (message: string | null) => void;
    vi.spyOn(snowdrop!.sync, 'updateProfile').mockReturnValue(
      new Promise<string | null>((resolve) => {
        finish = resolve;
      }),
    );
    open();
    type('About', 'Hello');
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(save().textContent).toBe('Saving…');
    expect(save().disabled).toBe(true);
    // Read-only, not disabled: a disabled field would drop its focus (M15).
    expect(input('About').readOnly).toBe(true);
    await act(async () => {
      finish(null);
      await tick();
    });
    // Saved: the profile now says so, and the bar is gone.
    expect(unsavedBar()).toBeNull();
  });

  it('shows a failure inline and keeps what was typed', async () => {
    vi.spyOn(snowdrop!.sync, 'updateProfile').mockResolvedValue("Couldn't save your profile.");
    open();
    type('About', 'Hello');
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(screen.getByRole('alert').textContent).toBe("Couldn't save your profile.");
    expect(input('About').value).toBe('Hello');
    expect(save().disabled).toBe(false);
    // Editing again clears the message.
    type('About', 'Hello again');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it("cuts text to Signal's limits and counts what is left", () => {
    open();
    type('First name', 'x'.repeat(40));
    expect(input('First name').value).toHaveLength(26);
    type('About', '🙂'.repeat(140));
    expect(input('About').value).toBe('🙂'.repeat(128));
    type('About', 'line one\nline two');
    expect(input('About').value).toBe('line oneline two');
    type('Last name', 'y'.repeat(20));
    expect(screen.getByText('6')).toBeTruthy();
  });

  it('drops the emoji when the about text is emptied, and offers one only with some text', () => {
    open();
    type('About', '');
    expect(screen.queryByRole('button', { name: 'Remove emoji' })).toBeNull();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Add emoji' }).disabled).toBe(
      true,
    );
    type('About', 'Hello');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Add emoji' }).disabled).toBe(
      false,
    );
  });

  it('removes the emoji on request and saves without it', async () => {
    const spy = vi.spyOn(snowdrop!.sync, 'updateProfile');
    open();
    type('About', 'Hello');
    // The demo profile starts with an emoji.
    fireEvent.click(screen.getByRole('button', { name: 'Remove emoji' }));
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(spy.mock.calls[0]![0]).toMatchObject({ about: 'Hello', aboutEmoji: '' });
  });

  it('discards edits', () => {
    open();
    const before = input('About').value;
    type('About', 'something else');
    fireEvent.click(screen.getByRole('button', { name: 'Discard changes' }));
    expect(input('About').value).toBe(before);
    expect(unsavedBar()).toBeNull();
  });

  it('keeps unsaved edits when the page is left and opened again, until Discard', () => {
    const first = open();
    type('About', 'Half written');
    expect(unsavedBar()?.textContent).toMatch(/unsaved profile changes/u);
    first.unmount();
    open();
    expect(input('About').value).toBe('Half written');
    expect(unsavedBar()).not.toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Discard changes' }));
    expect(input('About').value).not.toBe('Half written');
    expect(unsavedBar()).toBeNull();
  });

  it('stages a new photo and a removal, and sends them with Save', async () => {
    const spy = vi.spyOn(snowdrop!.sync, 'updateProfile');
    const { container } = open();
    const file = container.querySelector<HTMLInputElement>('input[type="file"]')!;
    await act(async () => {
      fireEvent.change(file, {
        target: { files: [new File(['x'], 'a.png', { type: 'image/png' })] },
      });
      await tick();
    });
    await waitFor(() => {
      expect(save().disabled).toBe(false);
    });
    expect(container.querySelector('img')?.getAttribute('src')).toBe('data:image/jpeg;base64,AAAA');
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(spy.mock.calls[0]![0].avatar).toEqual({ contentType: 'image/jpeg', base64: 'AAAA' });
    expect(self().avatarUrl).toBe('data:image/jpeg;base64,AAAA');

    fireEvent.click(screen.getByRole('button', { name: 'Remove photo' }));
    expect(container.querySelector('img')).toBeNull();
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect(spy.mock.calls[1]![0].avatar).toBeNull();
    expect(self().avatarUrl).toBeUndefined();
  });

  it('says so when the picked file is not an image it can read', async () => {
    const lib = await import('@/ui/lib/avatarImage');
    vi.mocked(lib.prepareAvatar).mockRejectedValueOnce(new Error('bad'));
    const { container } = open();
    const file = container.querySelector<HTMLInputElement>('input[type="file"]')!;
    await act(async () => {
      fireEvent.change(file, { target: { files: [new File(['x'], 'a.txt')] } });
      await tick();
    });
    expect(screen.getByRole('alert').textContent).toMatch(/couldn't read that image/iu);
    expect(unsavedBar()).toBeNull();
  });

  it('keeps focus in the field while it saves and after it fails, so Enter tries again (M15)', async () => {
    let settle!: (failure: string | null) => void;
    const spy = vi.spyOn(snowdrop!.sync, 'updateProfile').mockReturnValueOnce(
      new Promise((resolve) => {
        settle = resolve;
      }),
    );
    open();
    type('First name', 'Ada');
    const first = input('First name');
    first.focus();
    await act(async () => {
      fireEvent.submit(first.form!);
      await tick();
    });
    expect(spy).toHaveBeenCalledTimes(1);
    for (const name of ['First name', 'Last name', 'About']) {
      expect(input(name).disabled).toBe(false);
      expect(input(name).readOnly).toBe(true);
      expect(input(name).getAttribute('aria-busy')).toBe('true');
    }
    expect(document.activeElement).toBe(first);
    await act(async () => {
      settle('Check your connection and try again.');
      await tick();
    });
    expect(screen.getByRole('alert').textContent).toMatch(/Check your connection/u);
    expect(document.activeElement).toBe(first);
    expect(first.readOnly).toBe(false);
    await act(async () => {
      fireEvent.submit(first.form!);
      await tick();
    });
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('has no axe violations while idle, edited, and failed', async () => {
    const { container } = open();
    expect((await axe(container)).violations).toEqual([]);
    type('About', 'Hello');
    expect((await axe(container)).violations).toEqual([]);
    vi.spyOn(snowdrop!.sync, 'updateProfile').mockResolvedValue("Couldn't save your profile.");
    await act(async () => {
      fireEvent.click(save());
      await tick();
    });
    expect((await axe(container)).violations).toEqual([]);
  });
});

describe('Settings → Profile photo after a restart', () => {
  const STORED = 'data:image/jpeg;base64,STORED';

  /** What signal-cli's own store would answer: the session itself knows no photo. */
  function storedPhoto(photo: string | null) {
    const resolve = vi.fn(() => Promise.resolve(photo));
    Object.assign(snowdrop!.backend, {
      resolveAvatarUrl: resolve,
      peekAvatarUrl: () => undefined,
    });
    (snowdrop!.backend.capabilities as FeatureStore).setFeature('avatarUrls', true);
    return resolve;
  }

  const shownPhoto = (container: HTMLElement) =>
    container.querySelector('img')?.getAttribute('src') ?? null;

  it('shows the stored photo although this session never set one', async () => {
    installFakeIO();
    const resolve = storedPhoto(STORED);
    expect(self().avatarUrl).toBeUndefined();
    const { container } = open();
    expect(shownPhoto(container)).toBeNull();
    await act(async () => {
      for (const io of FakeIO.instances) io.emit(true);
      await Promise.resolve();
    });
    expect(resolve).toHaveBeenCalledWith({ kind: 'contact', id: self().id });
    expect(shownPhoto(container)).toBe(STORED);
    expect(screen.getByRole('button', { name: 'Change photo' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Remove photo' })).toBeTruthy();
    vi.unstubAllGlobals();
  });

  it('offers "Add photo" when none is stored', async () => {
    installFakeIO();
    storedPhoto(null);
    const { container } = open();
    await act(async () => {
      for (const io of FakeIO.instances) io.emit(true);
      await Promise.resolve();
    });
    expect(shownPhoto(container)).toBeNull();
    expect(screen.getByRole('button', { name: 'Add photo' })).toBeTruthy();
    vi.unstubAllGlobals();
  });
  it('follows a change made elsewhere in the fields that were not edited, and keeps an edit', () => {
    open();
    type('About', 'Typed here');
    act(() => {
      snowdrop!.stores.session.getState().setSelf({
        ...self(),
        profileGivenName: 'Phone',
        profileName: 'Phone',
        about: 'Set on the phone',
      });
    });
    expect(input('First name').value).toBe('Phone');
    expect(input('About').value).toBe('Typed here');
    expect(save().disabled).toBe(false);
  });

  it('leaves Save off when nothing was edited and the profile changed elsewhere', () => {
    open();
    act(() => {
      snowdrop!.stores.session.getState().setSelf({
        ...self(),
        profileGivenName: 'Phone',
        profileName: 'Phone',
      });
    });
    expect(input('First name').value).toBe('Phone');
    expect(unsavedBar()).toBeNull();
  });

  it('turns Save off when the stored profile catches up with the edit', () => {
    open();
    type('About', 'Same words');
    expect(save().disabled).toBe(false);
    act(() => {
      snowdrop!.stores.session.getState().setSelf({ ...self(), about: 'Same words' });
    });
    expect(unsavedBar()).toBeNull();
  });
});
