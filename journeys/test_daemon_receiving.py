"""
The daemon tier, receiving: each kind of message a contact can send, arriving through the fake Signal and the daemon, and
what the user sees of it.
"""
from common import send
from daemon_steps import ARRIVAL_MS, PNG, QUOTE, chat_shows, message_with, open_chat, until
from harness import journey

DELETED = 'document.body.textContent.includes("This message was deleted")'


@journey(backend='daemon')
def a_contact_quoting_our_message_shows_the_quote_above_their_reply(page, world):
    """We send a message, the contact replies to it with a quote: their reply shows our message quoted above it."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    send(page, 'dinner at eight?')
    until(page, lambda: 'dinner at eight?' in ada.texts(), 'the contact to receive the message')
    ours = [m for m in ada.sent('text') if m['text'] == 'dinner at eight?'][0]
    ada.replies_to('yes please', ours, quote_text='dinner at eight?')
    page.wait_for(f'!!({message_with("yes please")})', ARRIVAL_MS)
    page.wait_for(f'!!({message_with("yes please")}).querySelector({QUOTE!r})', ARRIVAL_MS)
    page.expect(f'({message_with("yes please")}).querySelector({QUOTE!r}).textContent.includes("dinner at eight?")', 'the quote does not show our message')


@journey(backend='daemon')
def a_mention_of_us_shows_as_a_mention(page, world):
    """A contact writes a message that mentions us: the message shows the mention as a mention (not the placeholder character). The cast's mention command writes to a direct chat."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    ada.mentions_us('￼ is here', 0)
    open_chat(page, ada)
    page.wait_for(f'!!({message_with("is here")})', ARRIVAL_MS)
    page.wait_for(f'!!({message_with("is here")}).querySelector("[class*=_mention_]")', ARRIVAL_MS)
    page.expect(f'!!({message_with("is here")}).querySelector("[class*=_mention_]")', 'the mention shows as plain text')
    page.expect(f'!({message_with("is here")}).textContent.includes("\\ufffc")', 'the placeholder character shows')


@journey(backend='daemon')
def a_file_and_an_image_from_a_contact_show_in_the_chat(page, world):
    """The contact sends a text file and then an image: the file shows by name, and the image loads and is drawn."""
    ada = world.contact('Ada')
    page.open()
    ada.says('files coming')
    open_chat(page, ada)
    page.wait_for(chat_shows('files coming'))
    ada.sends_file('minutes.txt', 'text/plain', text='the minutes')
    page.wait_for(f'!!({message_with("the minutes")})', ARRIVAL_MS)
    page.wait_for(f'({message_with("the minutes")}).textContent.includes("minutes.txt")', ARRIVAL_MS)
    ada.sends_file('dot.png', 'image/png', text='a picture', data=PNG)
    page.wait_for(f'!!({message_with("a picture")})', ARRIVAL_MS)
    page.wait_for(f'(() => {{ const i = ({message_with("a picture")}).querySelector("img"); return !!i && i.complete && i.naturalWidth > 0; }})()', ARRIVAL_MS)


@journey(backend='daemon')
def a_contacts_edit_replaces_their_text_and_marks_it_edited(page, world):
    """The contact edits a message they sent: the chat shows the new text marked edited, and the old text is gone."""
    ada = world.contact('Ada')
    page.open()
    first = ada.says('meet at sevn')
    open_chat(page, ada)
    page.wait_for(chat_shows('meet at sevn'))
    ada.edits(first, 'meet at seven')
    page.wait_for(chat_shows('meet at seven'), ARRIVAL_MS)
    page.expect(f'({message_with("meet at seven")}).textContent.includes("(edited)")', 'the edited message is not marked edited')
    page.expect(chat_shows('meet at sevn', 0), 'the old text is still shown')


@journey(backend='daemon')
def a_contact_deleting_their_message_leaves_a_deleted_line(page, world):
    """The contact deletes a message for everyone: the chat shows that the message was deleted, not its text."""
    ada = world.contact('Ada')
    page.open()
    first = ada.says('oops wrong chat')
    open_chat(page, ada)
    page.wait_for(chat_shows('oops wrong chat'))
    ada.deletes(first)
    page.wait_for(DELETED, ARRIVAL_MS)
    page.expect(chat_shows('oops wrong chat', 0), 'the deleted text is still shown')


@journey(backend='daemon')
def a_sticker_from_a_contact_is_drawn_in_the_chat(page, world):
    """The contact sends a sticker of a pack: the chat draws it (the sticker image loads through the daemon)."""
    ada = world.contact('Ada')
    pack = world.sticker_pack()
    page.open()
    ada.says('look')
    open_chat(page, ada)
    page.wait_for(chat_shows('look'))
    ada.sends_sticker(pack)
    sticker = '[data-snowdrop=message] img[data-snowdrop=sticker]'
    # The image is that sticker: a loaded image (not the "Sticker" fallback chip) fetched through the daemon, and its pack opens by title.
    page.wait_for(f'document.querySelector({sticker!r})?.src.startsWith("blob:") && document.querySelector({sticker!r}).naturalWidth > 0', ARRIVAL_MS)
    page.click(sticker)
    page.wait_for('document.querySelector("[data-snowdrop=sticker-pack]")?.closest("[role=dialog]")?.textContent.includes("Journey pack")', ARRIVAL_MS)
    page.wait_for('document.querySelector("[data-snowdrop=sticker-pack]")?.closest("[role=dialog]")?.textContent.includes("1 sticker")', ARRIVAL_MS)


@journey(backend='daemon')
def a_contact_setting_the_disappearing_timer_shows_a_line_in_the_chat(page, world):
    """The contact turns on disappearing messages for the chat: a line in the chat says the timer changed."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    ada.sets_timer(3600)
    page.wait_for('[...document.querySelectorAll("[data-snowdrop=system-message]")].some((m) => /disappearing/i.test(m.textContent) && /1 hour/i.test(m.textContent))', ARRIVAL_MS)


@journey(backend='daemon')
def a_message_under_a_disappearing_timer_goes_when_its_time_is_up_after_it_is_read(page, world):
    """A contact's message arrives under a 3 second timer in the open chat: it shows, and goes from the chat a few seconds after it was read, while the message before it stays."""
    ada = world.contact('Ada')
    page.open()
    ada.says('stays')
    open_chat(page, ada)
    page.wait_for(chat_shows('stays'))
    ada.says('here and gone', expire_timer=3)
    page.wait_for(chat_shows('here and gone'), ARRIVAL_MS)
    page.wait_for(chat_shows('here and gone', 0), 20000)
    page.expect(chat_shows('stays'), 'the untimed message went too')


@journey(backend='daemon')
def a_voice_note_from_a_contact_is_drawn_as_a_voice_note(page, world):
    """A contact sends a voice note: the chat draws it as a voice note (not a file card), with its caption."""
    ada = world.contact('Ada')
    page.open()
    ada.says('listen')
    open_chat(page, ada)
    page.wait_for(chat_shows('listen'))
    ada.sends_file('voice.aac', 'audio/aac', text='a voice note', voice_note=True)
    page.wait_for(f'!!({message_with("a voice note")})', ARRIVAL_MS)
    page.wait_for(f'!!({message_with("a voice note")}).querySelector("[class*=_voice_]")', ARRIVAL_MS)
    page.expect(f'!({message_with("a voice note")}).querySelector("[data-audio]")', 'the voice note is drawn as an ordinary audio file')


@journey(backend='daemon')
def a_view_once_picture_says_to_open_it_on_the_phone_and_shows_no_picture(page, world):
    """A contact sends a view-once picture: the chat says to open it on the phone and draws no picture."""
    ada = world.contact('Ada')
    page.open()
    ada.says('one look')
    open_chat(page, ada)
    page.wait_for(chat_shows('one look'))
    ada.sends_file('once.png', 'image/png', text='for your eyes', data=PNG, view_once=True)
    page.wait_for(f'!!({message_with("for your eyes")})', ARRIVAL_MS)
    page.wait_for(f'({message_with("for your eyes")}).textContent.includes("View-once")', ARRIVAL_MS)
    page.expect(f'!({message_with("for your eyes")}).querySelector("img")', 'a view-once picture was drawn')


SYSTEM_LINES ='[...document.querySelectorAll("[data-snowdrop=system-message]")].map((m) => m.textContent)'
SAFETY_LINES = f'{SYSTEM_LINES}.filter((t) => t.includes("Safety Number with") && t.includes("has changed")).length'
OTHER_LINES = f'{SYSTEM_LINES}.filter((t) => !t.includes("Safety Number with")).length'


@journey(backend='daemon')
def a_contact_who_reinstalls_shows_one_safety_number_line_then_their_message(page, world):
    """A contact reinstalls Signal and writes: the chat shows one "Safety Number ... has changed" line and their message, with no
    unreadable-message line and no error; a second message adds no second line; and sending to them is not done without approval."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    send(page, 'ping')
    until(page, lambda: 'ping' in ada.texts(), 'the contact to receive the message')
    ada.reinstalls()
    ada.says('i am new here')
    page.wait_for(chat_shows('i am new here'), ARRIVAL_MS)
    page.wait_for(f'{SAFETY_LINES} === 1', ARRIVAL_MS)
    page.expect(f'{OTHER_LINES} === 0', 'the chat shows a line besides the safety number one, such as an unreadable message')
    ada.says('and again')
    page.wait_for(chat_shows('and again'), ARRIVAL_MS)
    page.expect(f'{SAFETY_LINES} === 1', 'a second message from the same new key drew a second safety number line')
    page.expect(chat_shows('i am new here'), 'the message under the new key is not shown once')
    # Sending is held for approval: the failed message offers the safety number review, and nothing reaches the contact.
    send(page, 'are you there?')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button, [data-snowdrop=message] button")].some((b) => /safety number/i.test(b.textContent))', ARRIVAL_MS)
    page.expect('!!document.querySelector("[role=dialog]") || [...document.querySelectorAll("[data-snowdrop=message] button")].some((b) => b.textContent.trim() === "Review safety number")', 'sending to the contact did not ask for approval')
    assert 'are you there?' not in ada.texts(), 'the message went to the contact without approval'
    # Everything we send her is refused while her new key is unapproved, so the app's read receipt, typing indicator and the
    # send itself log their failures (console.error), as they do under signal-cli once the changed key is on file.
    page.eval(
        'const keep = window.__errors.filter((e) => !["[send] send failed", "[sync] read receipt failed", "[send] typing indicator failed"].some((k) => e.includes(k)));'
        ' window.__errors.length = 0; window.__errors.push(...keep); return 1'
    )
