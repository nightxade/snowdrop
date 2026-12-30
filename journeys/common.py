"""Steps and selectors shared by the journeys."""
import json

COMPOSER = '[data-snowdrop=composer-input]'
MESSAGE = '[data-snowdrop=message]'
# The message list's scroll container (react-virtuoso's).
SCROLLER = '[data-snowdrop=message-pane] [data-virtuoso-scroller]'
JUMP_PILL = '[data-snowdrop=jump-to-present]'
# A sidebar row's preview line (a CSS-module class: only the stable prefix is matched).
PREVIEW = '[data-snowdrop=conversation-row] [class*="_previewText_"]'

# The message currently showing at the end of the list, as a JS expression (undefined while there is none: use `?.`).
LAST_MESSAGE = f'(() => {{ const m = document.querySelectorAll({MESSAGE!r}); return m[m.length - 1]; }})()'


def open_conversation(page, key):
    """Clicks a conversation in the sidebar, as a user would, and waits until its messages are shown.

    Being on the page is not enough: the virtualised list renders its rows `visibility: hidden` for a few
    frames while it scrolls to where it opens. A hidden row takes neither focus nor a click (`focus()`
    silently does nothing), and nobody can aim at what is not drawn yet."""
    conversation = page.eval(f'__journey.conversationId({key!r})')
    page.click(f'[data-conversation-id="{conversation}"]')
    page.wait_for(
        f'!!document.querySelector({COMPOSER!r}) && document.querySelectorAll({MESSAGE!r}).length > 0'
        f' && getComputedStyle({LAST_MESSAGE}).visibility === "visible"'
    )
    return conversation


def send(page, text, keys=False):
    """Types into the composer and presses Enter; waits until the message is in the list and sent
    (while it is pending the row is replaced when the send completes, which would take the focus with it).
    The text goes in as one input (`type_fast`); `keys=True` types it key by key, for a journey about typing."""
    page.click(COMPOSER)
    if keys:
        page.type(text)
    else:
        page.type_fast(text)
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r}) && {LAST_MESSAGE}.hasAttribute("data-pending") === false')


# How far the message list's end is below its view, in px.
DISTANCE = f'(() => {{ const s = document.querySelector({SCROLLER!r}); return s.scrollHeight - s.scrollTop - s.clientHeight; }})()'
# Half the list's visible height, at least 120 px: further than this, a list moved by script no longer holds its end
# (DECISIONS C1). The reader's own wheel lets go of it at once.
SLACK = f'(() => Math.max(120, Math.round(document.querySelector({SCROLLER!r}).clientHeight / 2)))()'
AT_BOTTOM = f'{DISTANCE} < 3'


def scroll_to_distance(page, px):
    """Leaves the message list `px` short of its end, by setting its scroll position (a user's drag
    lands anywhere; the exact distance is what the boundary journeys need). Waits first for the list's own
    re-aiming at its end (a few frames after a scroll to the bottom) to be over: a script is not a reader's input."""
    page.eval('new Promise((r) => setTimeout(r, 300))')
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop = s.scrollHeight - s.clientHeight - {px}; return 1;')
    page.wait_for(f'Math.abs({DISTANCE} - {px}) < 3')
    page.eval('new Promise((r) => setTimeout(r, 250))')  # the list reads the position it was left at


# The message at index `from_end` counting back from the newest (0 = newest).
def is_current(from_end):
    return f"""(() => {{
      const m = [...document.querySelectorAll({MESSAGE!r})];
      const e = m[m.length - 1 - {from_end}];
      return !!e && e.hasAttribute('data-current') && document.activeElement === e;
    }})()"""


def click_text(page, selector, text):
    """Clicks the element matching `selector` whose text is `text` (marked for the click, since a selector can't say it)."""
    page.eval(
        f'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const hit = [...document.querySelectorAll({selector!r})].find((e) => e.textContent.trim() === {text!r});'
        ' if (!hit) throw new Error("nothing to click"); hit.setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')


# ---------------------------------------------------------------- modes

# Stored settings a user would have chosen before the session (`journey(settings=...)`, or the walk's mode).
VIM_SETTINGS = {'plugins': {'vim-mode': {'enabled': True, 'settings': {'introShown': True, 'composer': True}}}}
# As it is when it is switched on: the composer is written in as without it.
VIM_KEYS_ONLY = {'plugins': {'vim-mode': {'enabled': True, 'settings': {'introShown': True}}}}
# Vim mode with the setting that would put every opened chat's focus in the composer (Vim must ignore it).
VIM_WITH_COMPOSER_ON_OPEN = {**VIM_SETTINGS, 'behaviour': {'focusComposerOnOpen': True}}
TUI_SETTINGS = {'appearance': {'shell': 'tui'}}
OTHER_THEME_SETTINGS = {'appearance': {'themeId': 'linen'}}

# Focus is on the message list: a message row, or the list's own scroller (never the composer or a row of the sidebar).
ON_LIST = 'document.activeElement?.matches("[data-snowdrop=message], [data-virtuoso-scroller]") === true'
IN_COMPOSER = f'document.activeElement === document.querySelector({COMPOSER!r})'
ON_SIDEBAR_ROW = 'document.activeElement?.matches("[data-snowdrop=sidebar] [data-conversation-id]") === true'


def settle(page, ms):
    """Lets the page run for `ms` (a late focus move, a debounce, a blink)."""
    page.eval(f'new Promise((r) => setTimeout(r, {int(ms)}))')


def painted(js):
    """`js` read just after a frame is painted: what the user sees. Between a row's change of height and that frame's
    paint the list has not corrected its scroll position yet, which a plain poll can land on."""
    return ('const frame = await new Promise((done) => requestAnimationFrame(() => { const c = new MessageChannel();'
            f' c.port1.onmessage = done; c.port2.postMessage(0); }})); return ({js});')


def quiet(page, frames=8, animations=True):
    """Waits for the page to stop moving: every animation and transition finished, then `frames` painted
    frames (layout observers, a virtualised list's re-measure and a debounce of a frame or two have run).
    Use it in place of `settle` where the thing being waited for is the page catching up with a change.
    `animations=False` skips waiting for animations: for a page that always has one running (a loading
    skeleton's pulse, with motion on)."""
    wait = 'const running = document.getAnimations(); await Promise.all(running.map((a) => a.finished.catch(() => 0)));' if animations else ''
    page.eval(wait + f' for (let i = 0; i < {int(frames)}; i++) await new Promise((r) => requestAnimationFrame(r)); return 1;')


def held_in_view(page, selector, frames=10):
    """Brings the element to the middle of its list and waits until it has kept its place for `frames` painted
    frames: a row can be laid out again just after it is scrolled to, and a click would land beside it."""
    page.wait_for(
        f'const find = () => document.querySelector({selector!r}); if (!find()) return false;'
        ' find().scrollIntoView({ block: "center" }); let last;'
        f' for (let i = 0; i <= {int(frames)}; i++) {{ await new Promise((r) => requestAnimationFrame(r));'
        ' const top = find()?.getBoundingClientRect().top; if (top === undefined || (i > 0 && top !== last)) return false; last = top; }'
        ' return true;'
    )


def open_received_emoji(page):
    """In the open chat: scrolls up to a message with a custom emoji and opens the emoji's card."""
    emoji = 'button[aria-label^="Custom emoji"]'
    for _ in range(40):
        if page.eval(f'!!document.querySelector({emoji!r})'):
            break
        page.scroll(SCROLLER, -600)
        quiet(page)
    held_in_view(page, emoji)
    page.click(emoji)
    page.wait_for('document.activeElement?.matches("[data-card-primary]")')


def colour_of(css):
    """JS: the computed `rgb()` text of any CSS colour (a `var(--...)` too), as the page paints it."""
    return (
        f'(() => {{ const p = document.createElement("span"); p.style.color = {css!r}; document.body.appendChild(p);'
        ' const c = getComputedStyle(p).color; p.remove(); return c; })()'
    )


THEME_PICKER_HEADER = '[data-setting="appearance.theme"] button[aria-expanded]'


def open_theme_picker(page):
    """Settings > Appearance: expands the theme picker (collapsed until opened, as a click on its header would) and waits for the cards."""
    page.wait_for(f'!!document.querySelector({THEME_PICKER_HEADER!r})')
    if page.eval(f'document.querySelector({THEME_PICKER_HEADER!r}).getAttribute("aria-expanded") === "false"'):
        page.click(THEME_PICKER_HEADER)
    page.wait_for('!!document.querySelector("[data-theme-card=dusk]")')


def select_space(page, name):
    """Clicks a space's tile in the rail (its label starts with the name)."""
    click_text_starting(page, '[data-snowdrop=rail] button', name)


def click_text_starting(page, selector, prefix):
    page.eval(
        f'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const hit = [...document.querySelectorAll({selector!r})].find((e) => (e.getAttribute("aria-label") || e.textContent).trim().startsWith({prefix!r}));'
        ' if (!hit) throw new Error("nothing to click"); hit.setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')


MODE_PILL = '[data-snowdrop=vim-mode]'
VIM_CARET = '[data-snowdrop=vim-caret]'


def fill(page, key='dm-priya', count=40):
    """A conversation long enough to scroll."""
    # Not awaited inside the script (its 10 s limit would count a slow machine's timers against the journey):
    # the wait below polls for the last message instead.
    page.eval(f"return (void __journey.deliver({{ conversation: {key!r}, count: {count}, spacingMs: 20, text: 'filler' }}), 1)")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("filler {count}")', 30000)


TRAY = '[data-snowdrop=attachment-tray]'
# A one-pixel PNG, so the tray draws a real preview from an object URL.
PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='


def stage_file(page, name='a.txt', image=False):
    """Hands a file to the composer through its file input (the "Upload a file" route)."""
    make = (
        f"new File([Uint8Array.from(atob('{PNG}'), (c) => c.charCodeAt(0))], {name!r}, {{ type: 'image/png' }})"
        if image
        else f"new File(['abc'], {name!r}, {{ type: 'text/plain' }})"
    )
    page.eval(
        f"(() => {{ const dt = new DataTransfer(); dt.items.add({make});"
        " const i = document.querySelector('[data-snowdrop=composer] input[type=file]'); i.files = dt.files;"
        " i.dispatchEvent(new Event('change', { bubbles: true })); return 1; })()"
    )
    page.wait_for(f'!!document.querySelector({TRAY!r})')


# ---------------------------------------------------------------- live events from the network

def emit(page, event, payload):
    """Plays a backend event as if it came from the network (`__journey.emit`): an edit, a delete, a reaction, a request answered on the phone."""
    page.eval(f'return (__journey.emit({event!r}, {json.dumps(payload)}), 1)')


def deliver_and_find(page, key, text):
    """A message from the other person arrives in the open chat; returns its (author id, sent time)."""
    page.eval(f'__journey.deliver({{ conversation: {key!r}, count: 1, text: {text!r}, exact: true }})')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r})')
    author, _, sent = page.eval(f'{LAST_MESSAGE}.getAttribute("data-message-id")').rpartition(':')
    return author, int(sent)


def forget_expected_send_failures(page):
    """A journey that makes a send fail on purpose: the app logs it with `console.error`, which would fail the run."""
    page.eval(
        'const keep = window.__errors.filter((e) => !e.includes("[send] send failed"));'
        ' window.__errors.length = 0; window.__errors.push(...keep); return 1'
    )


# ---------------------------------------------------------------- menus

def open_menu(page, selector):
    """Focuses the element and opens its context menu from the keyboard (Shift+F10)."""
    # Until focus has landed: `focus()` on an element not shown yet does nothing, and Shift+F10 would then
    # open the menu of whatever still has focus (the chat's row in the sidebar).
    page.wait_for(f'(() => {{ const e = document.querySelector({selector!r}); e.focus(); return document.activeElement === e; }})()')
    page.key('F10', ['shift'])
    page.wait_for('!!document.querySelector("[role=menu]")')


def click_menu_item(page, text):
    """Clicks the open menu's item whose text contains `text` (a space's item starts with its emoji)."""
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const hit = [...document.querySelectorAll("[role^=menuitem]")].find((e) => e.textContent.trim().includes({text!r}));'
        ' if (!hit) throw new Error("no such menu item"); hit.setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')


# ---------------------------------------------------------------- voice notes

def deliver_voice_note(page, key, seconds=6):
    """A voice note from the other person arrives in the open chat (a playable WAV the app is given as a data: URL); returns (author id, sent time)."""
    import base64
    import struct
    rate = 8000
    n = seconds * rate
    samples = bytes((128 + (20 if (i // 40) % 2 else -20)) & 255 for i in range(n))
    header = b'RIFF' + struct.pack('<I', 36 + n) + b'WAVEfmt ' + struct.pack('<IHHIIHH', 16, 1, 1, rate, rate, 1, 8) + b'data' + struct.pack('<I', n)
    url = 'data:audio/wav;base64,' + base64.b64encode(header + samples).decode()
    author, sent = deliver_and_find(page, key, 'a voice note follows')
    sent += 1000
    emit(page, 'message', {
        'id': f'{author}:{sent}', 'conversationId': page.eval(f'__journey.conversationId({key!r})'), 'authorId': author,
        'sentAt': sent, 'receivedAt': sent, 'body': '', 'ranges': [], 'reactions': [], 'status': 'read', 'kind': 'normal',
        'attachments': [{'id': f'voice-{sent}', 'contentType': 'audio/wav', 'size': len(url), 'voiceNote': True, 'url': url}],
    })
    page.wait_for('document.querySelectorAll("[aria-label=\\"Voice message\\"]").length > 0')
    return author, sent


def deliver_disappearing(page, key, text, after_read_ms):
    """A message from the other person that disappears `after_read_ms` after it is read, arriving in the open chat (the demo's
    own deliveries carry no timer); returns (author id, sent time, the row's selector)."""
    author, _ = deliver_and_find(page, key, 'a plain message first')
    sent = int(page.eval('Date.now()')) + 5
    emit(page, 'message', {
        'id': f'{author}:{sent}', 'conversationId': page.eval(f'__journey.conversationId({key!r})'), 'authorId': author,
        'sentAt': sent, 'receivedAt': sent, 'body': text, 'ranges': [], 'reactions': [], 'attachments': [], 'status': 'read', 'kind': 'normal',
        'expiresAfterReadMs': after_read_ms,
    })
    row = f'[data-message-id="{author}:{sent}"]'
    page.wait_for(f'!!document.querySelector({row!r})')
    return author, sent, row


# ---------------------------------------------------------------- the connection

CONNECTION_BANNER = '[data-snowdrop=connection-banner]'


def drop_connection(page):
    """The connection goes away (the daemon stops): the banner shows, every command fails, and what arrives meanwhile waits for `restore_connection`."""
    page.eval('return await __journey.drop()')
    page.wait_for(f'!!document.querySelector({CONNECTION_BANNER!r})')


def restore_connection(page):
    """The connection comes back: the banner goes, and what waited arrives in a burst."""
    page.eval('return await __journey.restore()')
    page.wait_for(f'!document.querySelector({CONNECTION_BANNER!r})', 5000)


def forget_expected_errors(page):
    """A journey that works through an outage on purpose: the app logs each failed command with `console.error`, which would fail the run."""
    page.eval('return (window.__errors.length = 0, 1)')
