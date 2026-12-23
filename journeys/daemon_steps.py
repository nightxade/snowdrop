"""Steps shared by the daemon-tier journeys (test_daemon*.py): finding and opening a chat by who is in it, waiting for what
the fake Signal received, and driving the message actions the way a user does (keys, the hover bar, menus)."""
from common import COMPOSER, MESSAGE, PREVIEW, click_menu_item, click_text, is_current
from daemon_world import ARRIVAL_MS
from harness import ExpectationFailed, pump_until

ROW = '[data-snowdrop=conversation-row] [data-conversation-id]'
TYPING_LINE = '[data-snowdrop=typing-line]'
STATUS = '[data-snowdrop=message-status]'
CONNECTION_BANNER = '[data-snowdrop=connection-banner]'
HOVER_BAR = '[data-snowdrop=hover-bar]'
QUOTE = '[data-snowdrop=message-quote]'
PREVIEW_TEXTS = f'[...document.querySelectorAll({PREVIEW!r})].map((p) => p.textContent)'
ROW_LABELS = f'[...document.querySelectorAll({ROW!r})].map((b) => b.getAttribute("aria-label"))'


def row_of(contact):
    """JS: the sidebar button of the chat with this contact (a contact the daemon has no name for is titled by number)."""
    digits = ''.join(ch for ch in contact.number if ch.isdigit())
    return (
        f'[...document.querySelectorAll({ROW!r})].find((b) => (b.getAttribute("aria-label") || "").replace(/\\D/g, "").includes({digits!r}))'
    )


def row_titled(title):
    """JS: the sidebar button of the chat (a group) whose label contains the title."""
    return f'[...document.querySelectorAll({ROW!r})].find((b) => (b.getAttribute("aria-label") || "").includes({title!r}))'


def wait_for_row(page, contact):
    page.wait_for(f'!!({row_of(contact)})', ARRIVAL_MS)


def _click_row(page, row_js):
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' ({row_js}).setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')
    page.wait_for(f'!!document.querySelector({COMPOSER!r})')


def open_chat(page, contact):
    """Clicks the contact's chat in the sidebar, as a user would, and waits for the composer."""
    wait_for_row(page, contact)
    _click_row(page, row_of(contact))


def open_group(page, title):
    """Clicks the group's chat in the sidebar and waits for the composer."""
    page.wait_for(f'!!({row_titled(title)})', ARRIVAL_MS)
    _click_row(page, row_titled(title))


def texts_in_chat(page):
    return page.eval(f'[...document.querySelectorAll({MESSAGE!r})].map((m) => m.textContent)')


def chat_shows(text, count=1):
    """JS: exactly `count` messages of the open chat contain the text."""
    return f'[...document.querySelectorAll({MESSAGE!r})].filter((m) => m.textContent.includes({text!r})).length === {count}'


def message_with(text):
    """JS: the open chat's message row that contains the text (undefined while there is none)."""
    return f'[...document.querySelectorAll({MESSAGE!r})].find((m) => m.textContent.includes({text!r}))'


def confirm(page, label):
    """Waits for the open question (a dialog or an alert dialog) to offer a button with this label, and clicks it."""
    buttons = '[role=alertdialog] button, [role=dialog] button'
    page.wait_for(f'[...document.querySelectorAll({buttons!r})].some((b) => b.textContent.trim() === {label!r})', ARRIVAL_MS)
    click_text(page, buttons, label)


def hover_target(page, text):
    """The selector of the message row with this text, for `page.hover` (a selector that names one row, by its id)."""
    page.wait_for(f'!!({message_with(text)})', ARRIVAL_MS)
    return f'[data-snowdrop=message][data-message-id="{page.eval(message_with(text) + ".getAttribute(\'data-message-id\')")}"]'


def until(page, predicate, what, timeout_ms=ARRIVAL_MS):
    """Waits (the page keeps running) until a Python condition over the fake Signal holds."""
    if not pump_until(predicate, timeout_ms):
        raise ExpectationFailed(f'timed out after {timeout_ms} ms waiting for {what}')


def contact_has_received(contact, text):
    return lambda: text in contact.texts()


def contact_has(contact, *keys):
    """A condition: this person has been sent a message carrying all of `keys` (see `Contact.sent`)."""
    return lambda: bool(contact.sent(*keys))


def our_status(page, text):
    """JS: the delivery state mark of our message with this text, or undefined."""
    return (
        f'[...document.querySelectorAll({MESSAGE!r})].find((m) => m.textContent.includes({text!r}))'
        f'?.querySelector({STATUS!r})?.getAttribute("data-status")'
    )


TRAY = '[data-snowdrop=attachment-tray]'
PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='


def solid_png(side=96, rgb=(40, 140, 90)):
    """A valid PNG of one colour, `side` pixels square, as base64 (a profile photo needs more than one pixel)."""
    import base64
    import struct
    import zlib

    def chunk(kind, data):
        body = kind + data
        return struct.pack('>I', len(data)) + body + struct.pack('>I', zlib.crc32(body) & 0xFFFFFFFF)

    row = b'\x00' + bytes(rgb) * side
    header = struct.pack('>IIBBBBB', side, side, 8, 2, 0, 0, 0)
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(row * side)) + chunk(b'IEND', b'')
    return base64.b64encode(png).decode()


def stage_file(page, name='notes.txt', image=False, megabytes=0):
    """Hands a file to the composer through its file input (the "Upload a file" route) and waits for the tray.
    `megabytes` makes a file of that many MB of zeros (a video, by its name and type) instead of the small text one."""
    make = (
        f"new File([Uint8Array.from(atob('{PNG}'), (c) => c.charCodeAt(0))], {name!r}, {{ type: 'image/png' }})"
        if image
        else f"new File([new Uint8Array({megabytes} * 1024 * 1024)], {name!r}, {{ type: 'video/mp4' }})"
        if megabytes
        else f"new File(['some notes, a few bytes'], {name!r}, {{ type: 'text/plain' }})"
    )
    page.eval(
        f"(() => {{ const dt = new DataTransfer(); dt.items.add({make});"
        " const i = document.querySelector('[data-snowdrop=composer] input[type=file]'); i.files = dt.files;"
        " i.dispatchEvent(new Event('change', { bubbles: true })); return 1; })()"
    )
    page.wait_for(f'!!document.querySelector({TRAY!r})')


# ---------------------------------------------------------------- message actions, as a user takes them

def focus_message(page, text):
    """Moves focus to the message with this text as a user does: Escape from the composer lands on the newest message,
    Up goes back one at a time. Returns the message's row selector."""
    page.wait_for(f'!!({message_with(text)})', ARRIVAL_MS)
    back = page.eval(
        f'(() => {{ const all = [...document.querySelectorAll({MESSAGE!r})]; return all.length - 1 - all.indexOf({message_with(text)}); }})()'
    )
    page.click(COMPOSER)
    # While the open chat is still unread, Escape marks it read and stays in the composer: let it be read first.
    page.wait_for(f'!(document.querySelector({ROW + "[aria-current=page]"!r})?.getAttribute("aria-label") || "").includes("unread")', ARRIVAL_MS)
    page.key('Escape')
    page.wait_for(is_current(0))
    for step in range(1, back + 1):
        page.key('ArrowUp')
        page.wait_for(is_current(step))
    page.wait_for(f'document.activeElement === ({message_with(text)})')
    return f'[data-snowdrop=message][data-message-id="{page.eval(message_with(text) + ".getAttribute(\'data-message-id\')")}"]'


def reply_to(page, text, reply):
    """Replies to the message with this text from the keyboard (the message focused, `r`), types the reply and sends it."""
    focus_message(page, text)
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.type_fast(reply)
    page.key('Enter')
    page.wait_for(f'({message_with(reply)})?.hasAttribute("data-pending") === false')


def open_message_menu(page, text):
    """Opens the "More" menu of the message with this text, from its hover bar."""
    focus_message(page, text)
    page.key('F10', ['shift'])
    page.wait_for('!!document.querySelector("[role=menu]")')


def choose(page, item):
    click_menu_item(page, item)
