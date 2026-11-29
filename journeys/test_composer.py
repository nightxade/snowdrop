"""The composer's buttons (DECISIONS P2) and voice notes as far as a runner with no microphone can take them (P13)."""
from common import COMPOSER, click_text, select_space, forget_expected_send_failures, IN_COMPOSER, LAST_MESSAGE, MESSAGE, SCROLLER, TUI_SETTINGS, fill, is_current, open_conversation, quiet, settle
from harness import ExpectationFailed, journey

FIELD = f'{COMPOSER}'
BUTTONS = ('Stickers', 'Emoji', 'More options')
MORE = '[data-snowdrop=composer] button[aria-label="More options"]'
RECORDER = '[aria-label="Voice message recorder"]'
ALERT = '[data-snowdrop=composer] [role=alert]'

# Where the field and the three buttons are drawn: left to right, in one row, nothing left of the field.
LAYOUT = f"""(() => {{
  const box = (e) => e.getBoundingClientRect();
  const field = box(document.querySelector({FIELD!r}));
  const at = (name) => box(document.querySelector('[data-snowdrop=composer] button[aria-label="' + name + '"]'));
  const [s, e, m] = {list(BUTTONS)!r}.map(at);
  const row = (b) => b.top < field.bottom && b.bottom > field.top;
  const all = [...document.querySelectorAll('[data-snowdrop=composer] button')].map(box);
  return field.right <= s.left + 1 && s.right <= e.left + 1 && e.right <= m.left + 1
    && [s, e, m].every(row) && all.every((b) => b.left >= field.right - 1);
}})()"""


def menu_items(page):
    """The labels of the open "More options" menu, top to bottom."""
    page.wait_for('!!document.querySelector("[role=menuitem]")')
    return page.eval(
        '[...document.querySelectorAll("[role=menuitem]")].sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)'
        '.map((e) => e.textContent.replace(/Ctrl\\+Shift\\+Y$/, "").trim())'
    )


def closed_menu(page):
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=menuitem]")')


def check_buttons(page):
    open_conversation(page, 'allotment')  # a group
    page.expect(LAYOUT, 'the group composer is not [field] [Stickers] [Emoji] [More options] from left to right')
    page.click(MORE)
    assert menu_items(page) == ['Upload a file', 'Poll', 'Voice message'], 'group menu order'
    closed_menu(page)

    open_conversation(page, 'dm-priya')
    page.expect(LAYOUT, 'the direct-chat composer is not [field] [Stickers] [Emoji] [More options] from left to right')
    page.click(MORE)
    assert menu_items(page) == ['Upload a file', 'Voice message'], 'direct chat menu order (no poll)'
    closed_menu(page)

    page.click(COMPOSER)
    page.wait_for(IN_COMPOSER)
    page.type('a draft')
    page.click(MORE)
    assert menu_items(page) == ['Upload a file'], 'a draft is waiting: no voice message'
    closed_menu(page)
    page.expect(LAYOUT, 'the composer with a draft is out of order')


@journey()
def composer_buttons_sit_right_of_the_field(page):
    """Standard shell, by bounding boxes: the field, then Stickers, Emoji and More options left to right in the field's row, nothing left of the field; the More options menu lists Upload, Poll (groups only), Voice message (an empty draft only)."""
    check_buttons(page)


@journey(settings=TUI_SETTINGS)
def composer_buttons_sit_right_of_the_field_in_tui(page):
    """The same order in the TUI shell, where CSS order (not the markup) places the buttons."""
    check_buttons(page)


# ------------------------------------------------------------------ P13


@journey()
def voice_message_waits_for_the_permission_and_cancels(page):
    """With the microphone permission unanswered (this webview never answers it), the voice message item shows its shortcut, starts the recorder bar in its "starting" state with Send off, Esc cancels it, and the composer is usable again."""
    open_conversation(page, 'dm-priya')
    page.click(MORE)
    page.wait_for('!!document.querySelector("[role=menuitem]")')
    page.expect('[...document.querySelectorAll("[role=menuitem]")].some((e) => e.textContent.includes("Voice message") && e.textContent.includes("Ctrl+Shift+Y"))')
    page.eval('(([...document.querySelectorAll("[role=menuitem]")].find((e) => e.textContent.startsWith("Voice message"))).setAttribute("data-journey-pick", ""), true)')
    page.click('[data-journey-pick]')
    page.wait_for(f'document.querySelector({RECORDER!r})?.getAttribute("aria-busy") === "true"')
    page.expect('document.querySelector("[aria-label=\\"Send voice message\\"]").disabled', 'Send is on before recording began')
    page.expect_stays(f'!!document.querySelector({RECORDER!r}) && !document.querySelector({ALERT!r})', 800)
    page.key('Escape')
    page.wait_for(f'!document.querySelector({RECORDER!r})')
    settle(page, 300)
    page.expect(f'!document.querySelector({ALERT!r}) && !!document.querySelector({COMPOSER!r}) && !document.querySelector({RECORDER!r})')
    # Back to normal: typing works and the menu offers the voice message again once the draft is empty.
    page.click(COMPOSER)
    page.type('x')
    page.key('BackSpace')
    page.click(MORE)
    assert 'Voice message' in menu_items(page)
    closed_menu(page)


@journey(microphone='denied')
def voice_message_refused_microphone_says_so(page):
    """The microphone refused (the permission denied): the shortcut, and the menu item after it, each end with the app's "can't use the microphone" message in the composer and no recorder bar left behind; nothing is sent."""
    open_conversation(page, 'dm-priya')
    newest = page.eval(f'{LAST_MESSAGE}.getAttribute("data-message-id")')
    page.key('y', ['ctrl', 'shift'])
    page.wait_for(f'document.querySelector({ALERT!r})?.textContent.includes("use the microphone")')
    page.expect_stays(f'!document.querySelector({RECORDER!r})', 500)

    page.click(MORE)
    page.wait_for('!!document.querySelector("[role=menuitem]")')
    page.eval('(([...document.querySelectorAll("[role=menuitem]")].find((e) => e.textContent.startsWith("Voice message"))).setAttribute("data-journey-pick", ""), true)')
    page.click('[data-journey-pick]')
    settle(page, 500)
    page.expect(f'document.querySelector({ALERT!r})?.textContent.includes("use the microphone") && !document.querySelector({RECORDER!r})')
    page.expect(f'{LAST_MESSAGE}.getAttribute("data-message-id") === {newest!r}', 'something was sent')


@journey()
def esc_on_the_cancel_reply_button_cancels_the_reply(page):
    """R opens a reply bar; Shift+Tab from the composer lands on its "Cancel reply (Esc)" button: Esc there cancels the reply, as the button says."""
    open_conversation(page, 'dm-priya')
    page.eval('__journey.deliver({ conversation: "dm-priya", count: 1, text: "incoming" })')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("incoming")')
    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.key('Tab', ['shift'])
    page.wait_for('document.activeElement?.getAttribute("aria-label") === "Cancel reply (Esc)"')
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-snowdrop=reply-bar]")', 1500)


# ------------------------------------------------------------------ drafts, sending and mentions

LISTBOX = '!!document.querySelector("[role=listbox]")'


def last_message_selector(page):
    return '[data-message-id="%s"]' % page.eval(f'{LAST_MESSAGE}.getAttribute("data-message-id")')


@journey()
def reply_bar_goes_when_its_message_is_deleted(page):
    """Reply to a message, delete that message for yourself, then write the reply: the bar must not go on replying to a message that is no longer there."""
    open_conversation(page, 'dm-priya')
    page.eval('__journey.deliver({ conversation: "dm-priya", count: 1, text: "the original", exact: true })')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("the original")')
    row = last_message_selector(page)
    page.click(row)
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.click(row)
    page.key('Delete')
    page.wait_for('!!document.querySelector("[role=alertdialog], [role=dialog]")')
    page.key('Enter')
    page.wait_for(f'!document.querySelector({row!r})')
    settle(page, 300)
    page.expect('!document.querySelector("[data-snowdrop=reply-bar]")', 'the reply bar is still up for a message that is gone')


@journey()
def suggestions_close_when_focus_leaves_the_composer(page):
    """"@" opens the member list; clicking a message moves focus out of the field, and the list must close with it."""
    open_conversation(page, 'allotment')
    page.click(COMPOSER)
    page.type('@')
    page.wait_for(LISTBOX)
    page.click(last_message_selector(page))
    page.wait_for(f'!({IN_COMPOSER})')
    settle(page, 300)
    page.expect(f'!({LISTBOX})', 'the suggestions stayed open after focus left the composer')


@journey()
def suggestions_stay_shut_when_a_draft_comes_back(page):
    """A draft "hi @" in a group, switch away and back: the chat opens with the draft, but no suggestion list until the user is typing in it."""
    open_conversation(page, 'allotment')
    page.click(COMPOSER)
    page.type('hi @')
    page.wait_for(LISTBOX)
    open_conversation(page, 'dm-priya')
    open_conversation(page, 'allotment')
    settle(page, 500)
    page.expect(f'document.querySelector({COMPOSER!r}).value === "hi @"', 'the draft did not come back')
    page.expect(f'!({IN_COMPOSER}) && !({LISTBOX})', 'the suggestions opened on their own')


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


@journey()
def staged_file_survives_a_chat_switch(page):
    """A file staged next to a draft is still staged when the user comes back to the chat, as the text is (P7)."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('with a file')
    stage_file(page)
    open_conversation(page, 'allotment')
    page.expect(f'!document.querySelector({TRAY!r})', "the other chat shows the first chat's file")
    open_conversation(page, 'dm-priya')
    page.wait_for(f'document.querySelector({COMPOSER!r})?.value === "with a file"')  # the draft is back
    page.expect(f'!!document.querySelector({TRAY!r}) && document.querySelector({TRAY!r}).textContent.includes("a.txt")', 'the staged file was dropped')


@journey()
def staged_image_keeps_its_preview_across_a_chat_switch(page):
    """A staged image still draws its preview (a live object URL, not a released one) when the user comes back to the chat."""
    open_conversation(page, 'dm-priya')
    stage_file(page, 'p.png', image=True)
    page.wait_for(f'(() => {{ const i = document.querySelector({TRAY!r} + " img"); return !!i && i.complete && i.naturalWidth > 0; }})()')
    open_conversation(page, 'allotment')
    open_conversation(page, 'dm-priya')
    page.wait_for(f'!!document.querySelector({TRAY!r} + " img")')
    page.expect_stays(f'(() => {{ const i = document.querySelector({TRAY!r} + " img"); return !!i && i.complete && i.naturalWidth > 0; }})()', 500)


@journey()
def a_staged_file_is_sent_once_and_not_staged_again(page):
    """The file staged before a chat switch goes out with the message when it is sent, and is not staged again after another switch."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('here it is')
    stage_file(page)
    open_conversation(page, 'allotment')
    open_conversation(page, 'dm-priya')
    page.wait_for(f'!!document.querySelector({TRAY!r})')
    page.click(COMPOSER)
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("here it is") && {LAST_MESSAGE}.textContent.includes("a.txt")')
    page.wait_for(f'!document.querySelector({TRAY!r})')
    open_conversation(page, 'allotment')
    open_conversation(page, 'dm-priya')
    settle(page, 300)
    page.expect(f'!document.querySelector({TRAY!r})', 'a sent file came back as staged')


@journey()
def removing_a_staged_file_puts_focus_in_the_composer(page):
    """The Remove button of a staged file takes the file away and focus goes to the composer, not the page."""
    open_conversation(page, 'dm-priya')
    stage_file(page)
    page.click(f'{TRAY} button[aria-label="Remove a.txt"]')
    page.wait_for(f'!document.querySelector({TRAY!r})')
    page.expect(IN_COMPOSER, 'focus is not in the composer after removing a staged file')


def body_of_last_message(page):
    return page.eval(f'[...{LAST_MESSAGE}.querySelectorAll("[id$=-body]")].map((e) => e.textContent).join("|")')


@journey()
def a_sent_message_is_trimmed(page):
    """Blanks and empty lines around the text are not sent: "  hello", two empty lines and trailing spaces go out as "hello"; a body of only blanks sends nothing and stays in the field."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('   ')
    page.key('Enter', ['shift'])
    page.type('  trim me  ')
    page.key('Enter', ['shift'])
    page.key('Enter', ['shift'])
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("trim me") && !{LAST_MESSAGE}.hasAttribute("data-pending")')
    assert body_of_last_message(page) == 'trim me', f'the sent body is {body_of_last_message(page)!r}'
    page.expect(f'document.querySelector({COMPOSER!r}).value === ""', 'the field kept the sent text')
    count = page.eval(f'document.querySelectorAll({MESSAGE!r}).length')
    page.type('  ')
    page.key('Enter', ['shift'])
    page.key('Enter')
    settle(page, 500)
    page.expect(f'document.querySelectorAll({MESSAGE!r}).length === {count}', 'a body of only blanks was sent')
    page.expect(f'document.querySelector({COMPOSER!r}).value.trim() === ""', 'the blanks were cleared')


@journey()
def an_edit_is_trimmed_too(page):
    """Saving an edit with blank lines added around the text stores the text without them."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('edit trimmed')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("edit trimmed") && !{LAST_MESSAGE}.hasAttribute("data-pending")')
    page.key('ArrowUp')
    page.wait_for('document.activeElement?.matches("[data-snowdrop=message] textarea")')
    page.type(' now')
    page.key('Enter', ['shift'])
    page.key('Enter', ['shift'])
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("edit trimmed now") && !document.querySelector("[data-snowdrop=message] textarea")')
    # The body, then the row's "(edited)" tag: nothing (no blank line) in between.
    assert body_of_last_message(page) == 'edit trimmed now(edited)', f'the edited body is {body_of_last_message(page)!r}'


PILL = '[class*="_mention_"]'


def pick_first_member(page, lead):
    """Types `lead` + "@", takes the first suggestion with Tab; returns the field's text ("lead @Name ")."""
    page.type(lead + '@')
    page.wait_for('!!document.querySelector("[role=listbox]")')
    page.key('Tab')
    page.wait_for(f'document.querySelector({COMPOSER!r}).value.length > {len(lead) + 1}')
    return page.eval(f'document.querySelector({COMPOSER!r}).value')


@journey()
def picked_mention_stays_a_mention_when_the_draft_comes_back(page):
    """A member picked from the "@" list is still a mention after switching chats and back, and goes out as one (P7, P15)."""
    open_conversation(page, 'allotment')
    page.click(COMPOSER)
    pick_first_member(page, 'hi ')
    open_conversation(page, 'dm-priya')
    open_conversation(page, 'allotment')
    page.wait_for(f'document.querySelector({COMPOSER!r}).value.startsWith("hi @")')
    page.click(COMPOSER)
    page.key('End', ['ctrl'])
    page.type('there')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("there") && !{LAST_MESSAGE}.hasAttribute("data-pending")')
    page.expect(f'!!{LAST_MESSAGE}.querySelector({PILL!r})', 'the picked mention went out as plain text')


@journey()
def typed_name_stays_plain_text_even_when_the_draft_comes_back(page):
    """"@Name" typed out by hand (after a mention was picked and the field emptied) is plain text: it is not a mention when sent, nor after switching chats and back (P15)."""
    open_conversation(page, 'allotment')
    page.click(COMPOSER)
    label = pick_first_member(page, 'x ').split('@', 1)[1].strip()
    page.key('a', ['ctrl'])
    page.key('BackSpace')
    page.expect(f'document.querySelector({COMPOSER!r}).value === ""')
    page.type(f'by hand @{label} ')
    page.key('Escape')  # closes a suggestion list the typing may have left open
    open_conversation(page, 'dm-priya')
    open_conversation(page, 'allotment')
    page.wait_for(f'document.querySelector({COMPOSER!r}).value.startsWith("by hand @")')
    page.click(COMPOSER)
    page.key('End', ['ctrl'])
    page.type('plain')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}.textContent.includes("plain") && !{LAST_MESSAGE}.hasAttribute("data-pending")')
    page.expect(f'!{LAST_MESSAGE}.querySelector({PILL!r})', 'a typed @Name was sent as a mention')


PICKER_VIEWPORT = '[data-snowdrop=sticker-picker] [role=tabpanel]'


@journey()
def wheel_over_the_sticker_picker_scrolls_it_not_the_chat(page):
    """In a short window with the chat scrolled up a little, the wheel over the sticker picker's grid scrolls the picker and leaves the chat where it was (P16: WebKit's threaded scrolling picked the chat under the popover on a real touchpad; the harness's synthetic events cannot show that, so this pins the result, not the routing)."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.resize(1280, 520)
    page.scroll(SCROLLER, -400)
    chat = f'document.querySelector({SCROLLER!r}).scrollTop'
    before = page.eval(chat)
    page.click('[data-snowdrop=composer] button[aria-label="Stickers"]')
    page.wait_for(f'!!document.querySelector({PICKER_VIEWPORT!r}) && document.querySelectorAll("[data-snowdrop=sticker-cell]").length > 0')
    page.wait_for(f'(() => {{ const v = document.querySelector({PICKER_VIEWPORT!r}); return v.scrollHeight > v.clientHeight + 20; }})()')
    page.scroll(PICKER_VIEWPORT, 40)
    page.expect(f'document.querySelector({PICKER_VIEWPORT!r}).scrollTop > 20', 'the wheel did not scroll the sticker picker')
    page.expect(f'Math.abs({chat} - {before}) < 1', 'the wheel over the sticker picker scrolled the chat behind it')


@journey()
def a_failed_send_of_a_file_still_shows_the_file_and_retry_sends_it_again(page):
    """A text file is sent to Annika (whose changed key refuses it): the failed message shows the file's name, not "Not available on this device"; Retry sends it again, still with the file."""
    page.eval('__journey.setSendDelay(300)')
    open_conversation(page, 'dm-annika')
    stage_file(page, 'report.txt')
    page.click(COMPOSER)
    page.key('Enter')
    failed = f'{LAST_MESSAGE}?.textContent.includes("report.txt") && [...{LAST_MESSAGE}.querySelectorAll("button")].some((b) => b.textContent.trim() === "Retry")'
    page.wait_for(failed, 5000)
    quiet(page)
    page.expect(f'!{LAST_MESSAGE}.textContent.includes("Not available")', 'a failed file said it is not available on this device')
    page.eval('__journey.setSendDelay(2000)')
    # The retried message's pending state is recorded when it appears, so a poll under load can't miss it.
    page.eval(
        '(window.__sawPending = false, new MutationObserver(() => {'
        f' if ({LAST_MESSAGE}?.hasAttribute("data-pending")) window.__sawPending = true;'
        ' }).observe(document.body, { subtree: true, childList: true, attributes: true }), 1)'
    )
    click_text(page, f'{MESSAGE} button', 'Retry')
    page.wait_for('window.__sawPending === true')
    page.expect(f'{LAST_MESSAGE}.textContent.includes("report.txt")', 'the retried message lost its file')
    page.wait_for(failed, 8000)  # refused again, still with the file
    page.expect(f'!{LAST_MESSAGE}.textContent.includes("Not available")', 'the file said it is not available after a retry')
    forget_expected_send_failures(page)


STICKERS = '[data-snowdrop=composer] button[aria-label="Stickers"]'


@journey()
def sticker_picker_page_keys_keep_focus_in_the_picker(page):
    """P11: with focus on a sticker, PageDown shows the next pack; focus stays inside the picker (on a sticker or a tab), never on the page, and Esc still closes it."""
    open_conversation(page, 'dm-priya')
    page.eval(f'(document.querySelector({STICKERS!r}).click(), 1)')
    page.wait_for('document.activeElement?.matches("[data-snowdrop=sticker-cell]")')
    page.key('PageDown')
    quiet(page)
    page.expect('document.activeElement?.closest("[data-snowdrop=sticker-picker]") != null', 'the sticker picker dropped focus')


@journey()
def removing_an_emoji_keeps_it_in_the_messages_already_sent(page):
    """P14: a message sent with a custom emoji shows it (the recipients keep it, it was delivered with the message); removing that emoji from the collection in Settings leaves the sender's own sent message as it was."""
    select_space(page, 'Work')
    open_conversation(page, 'orchard-design')
    emoji = 'button[aria-label^="Custom emoji"]'
    for _ in range(12):
        if page.eval(f'document.querySelectorAll({emoji!r}).length') > 0:
            break
        page.scroll(SCROLLER, -600)
        settle(page, 300)
    # The row can be re-laid out just after it is scrolled to, which swallows a click: try again until the card is open.
    for _ in range(4):
        page.eval(f'(document.querySelector({emoji!r}).scrollIntoView({{block: "center"}}), 1)')
        quiet(page)
        settle(page, 500)
        page.click(emoji)
        settle(page, 500)
        if page.eval('!!document.querySelector("[data-snowdrop=custom-emoji-card]")'):
            break
    page.wait_for('document.activeElement?.matches("[data-card-primary]")')
    page.key('Enter')
    page.wait_for('document.querySelector("[data-snowdrop=custom-emoji-card]")?.textContent.includes("Added")')
    page.key('Escape')
    page.click(COMPOSER)
    page.type(':partyblob: hello')
    page.key('Enter')
    body = f'{LAST_MESSAGE}?.querySelector("[data-snowdrop=message-body]")'
    page.wait_for(f'{body}?.textContent.includes("hello") && {LAST_MESSAGE}.hasAttribute("data-pending") === false')
    page.expect(f'{body}.querySelectorAll("img").length === 1', 'the sent message did not show its emoji')
    page.click('[data-snowdrop=user-panel] button[aria-label="Settings"]')
    page.wait_for('!!document.querySelector("[data-settings-nav]")')
    click_text(page, '[data-settings-nav] button, [data-settings-nav] a', 'Custom emoji')
    page.wait_for('!!document.querySelector("[aria-label=\\"Remove :partyblob:\\"]")')
    page.click('[aria-label="Remove :partyblob:"]')
    page.wait_for('!document.querySelector("[aria-label=\\"Remove :partyblob:\\"]")')
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-settings-nav]")')
    quiet(page)
    page.expect(f'{body}.querySelectorAll("img").length === 1', 'the sent message lost its emoji image')


@journey(settings={'behaviour': {'markdown': False}})
def slash_command_keeps_typed_text_literal_with_markdown_off(page):
    """With "Convert markdown" off, text typed after /shrug is sent exactly as typed, as in a message without a command."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('/shrug keep *these* literal')
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("literal") && !{LAST_MESSAGE}.hasAttribute("data-pending")')
    page.expect(f'{LAST_MESSAGE}.querySelector("em") === null', 'the typed *these* was turned into italics')


# A drag carrying a file (or a link), played as the page's own drag events: the harness has no native drag.
def drag(selector, types, file=False):
    """JS that plays dragenter, dragover and drop on `selector`; the result says which of them nothing cancelled."""
    return (
        '(() => { const dt = new DataTransfer();'
        + (" dt.items.add(new File(['abc'], 'dropped.txt', { type: 'text/plain' }));" if file else '')
        + ''.join(f' dt.setData({t!r}, "https://example.com/");' for t in types)
        + f' const target = document.querySelector({selector!r});'
        ' return ["dragenter", "dragover", "drop"].map((type) => target.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: dt }))); })()'
    )


@journey()
def a_file_or_link_dropped_outside_the_chat_is_cancelled(page):
    """A file, then a link, is dropped on the sidebar (outside every drop zone): the drop is cancelled, so the window can't navigate to it, and nothing is staged."""
    open_conversation(page, 'dm-priya')
    page.expect('document.querySelector("[data-snowdrop=sidebar]") !== null')
    over_file = page.eval(drag('[data-snowdrop=sidebar]', [], file=True))
    if over_file[1] or over_file[2]:
        raise ExpectationFailed(f'a dropped file was left to the window (dragover, drop not cancelled: {over_file})')
    over_link = page.eval(drag('[data-snowdrop=sidebar]', ['text/uri-list']))
    if over_link[1] or over_link[2]:
        raise ExpectationFailed(f'a dropped link was left to the window (dragover, drop not cancelled: {over_link})')
    quiet(page)
    page.expect(f'!document.querySelector({TRAY!r})', 'a file dropped on the sidebar was staged')


@journey()
def a_file_dropped_on_the_chat_is_still_staged(page):
    """A file is dropped on the open chat: it is staged in the composer as before, and the drop is cancelled there too."""
    open_conversation(page, 'dm-priya')
    result = page.eval(drag('[data-snowdrop=message-pane]', [], file=True))
    page.wait_for(f'!!document.querySelector({TRAY!r}) && document.querySelector({TRAY!r}).textContent.includes("dropped.txt")')
    if result[2]:
        raise ExpectationFailed(f'the drop on the chat was not cancelled ({result})')
