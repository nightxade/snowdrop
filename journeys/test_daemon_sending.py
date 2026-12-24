"""
The daemon tier, sending: each thing a user can send from a chat, driven in the UI the way a user does it, with what the
cast (the fake Signal's people) receives checked through `Contact.sent` (see journeys/daemon_world.py).
"""
from common import COMPOSER, DISTANCE, MESSAGE, SCROLLER, click_text, send
from daemon_steps import HOVER_BAR, QUOTE, choose, chat_shows, confirm, open_message_menu, contact_has, contact_has_received, focus_message, hover_target, message_with, open_chat, open_group, reply_to, row_of, stage_file, until, wait_for_row
from daemon_world import ARRIVAL_MS
from harness import journey


@journey(backend='daemon')
def a_reply_reaches_the_contact_as_a_quote_of_their_message(page, world):
    """We reply to the contact's message from the keyboard: the reply shows in the chat with their message quoted, and the contact receives it as a quote naming their message."""
    ada = world.contact('Ada')
    page.open()
    theirs = ada.says('which day suits you')
    open_chat(page, ada)
    page.wait_for(chat_shows('which day suits you'))
    reply_to(page, 'which day suits you', 'tuesday works')
    until(page, contact_has(ada, 'quote'), 'the contact to receive a quote')
    quote = ada.sent('quote')[0]
    assert quote['text'] == 'tuesday works', quote
    assert quote['quote']['id'] == theirs and quote['quote']['author'] == ada.aci, quote
    page.expect(f'!!({message_with("tuesday works")}).querySelector({QUOTE!r})', 'our reply does not show the quote')
    page.expect(f'({message_with("tuesday works")}).querySelector({QUOTE!r}).textContent.includes("which day suits you")', 'the quote does not show the quoted text')


@journey(backend='daemon')
def an_edit_reaches_the_contact_as_an_edit_of_the_message(page, world):
    """We send a message and edit it with Up in the empty composer: our message shows the new text marked edited, and the contact receives an edit naming the original message."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    send(page, 'see you at nine')
    until(page, contact_has_received(ada, 'see you at nine'), 'the contact to receive the message')
    original = [m for m in ada.sent('text') if m['text'] == 'see you at nine'][0]
    page.key('ArrowUp')
    page.wait_for('!!document.querySelector("[data-snowdrop=message] textarea")')
    page.type_fast(' sharp')
    page.key('Enter')
    page.wait_for(f'!document.querySelector("[data-snowdrop=message] textarea") && !!({message_with("see you at nine sharp")})', ARRIVAL_MS)
    until(page, contact_has(ada, 'edit'), 'the contact to receive the edit')
    edit = ada.sent('edit')[0]['edit']
    assert edit['target_timestamp'] == original['timestamp'] and edit['text'] == 'see you at nine sharp', edit
    page.expect(f'({message_with("see you at nine sharp")}).textContent.includes("(edited)")', 'our edited message is not marked edited')


@journey(backend='daemon')
def deleting_for_everyone_reaches_the_contact_as_a_delete_of_the_message(page, world):
    """We delete our message for everyone (the question is asked and confirmed): our row says we deleted it, and the contact receives a delete naming that message."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    send(page, 'wrong chat, sorry')
    until(page, contact_has_received(ada, 'wrong chat, sorry'), 'the contact to receive the message')
    original = [m for m in ada.sent('text') if m['text'] == 'wrong chat, sorry'][0]
    focus_message(page, 'wrong chat, sorry')
    page.key('Delete')
    page.wait_for('!!document.querySelector("[role=alertdialog]")')
    page.expect('document.querySelector("[role=alertdialog]").textContent.includes("Delete for everyone")', 'the question is not about deleting for everyone')
    click_text(page, '[role=alertdialog] button', 'Delete for everyone')
    page.wait_for('!document.querySelector("[role=alertdialog]")')
    page.wait_for('document.body.textContent.includes("You deleted this message")', ARRIVAL_MS)
    until(page, contact_has(ada, 'delete'), 'the contact to receive the delete')
    assert ada.sent('delete')[0]['delete'] == original['timestamp'], ada.sent('delete')


@journey(backend='daemon')
def a_file_with_a_caption_reaches_the_contact_as_an_attachment(page, world):
    """We stage a file, add a caption and send: the message shows with its caption and file, and the contact receives a message with that caption and an attachment of that name and type."""
    ada = world.contact('Ada')
    world.accepts_uploads()
    page.open()
    ada.says('can you send the notes')
    open_chat(page, ada)
    page.wait_for(chat_shows('can you send the notes'))
    page.click(COMPOSER)
    stage_file(page, 'notes.txt')
    page.click(COMPOSER)
    page.type_fast('here they are')
    page.key('Enter')
    page.wait_for(f'!!({message_with("here they are")}) && ({message_with("here they are")}).hasAttribute("data-pending") === false', ARRIVAL_MS)
    until(page, contact_has(ada, 'attachments'), 'the contact to receive the attachment')
    got = ada.sent('attachments')[0]
    assert got['text'] == 'here they are', got
    assert [(a['file_name'], a['content_type']) for a in got['attachments']] == [('notes.txt', 'text/plain')], got
    page.expect(f'({message_with("here they are")}).textContent.includes("notes.txt")', 'our message does not show the file')


@journey(backend='daemon')
def a_20_mb_video_reaches_the_contact_where_one_over_the_old_request_limit_used_to_crash_signal_cli(page, world):
    """We stage a 20 MB video (about 27 MB as a data URI, over the 20,000,000 characters signal-cli used to refuse) and send it: the message goes through and the contact receives the file at its full size."""
    ada = world.contact('Ada')
    world.accepts_uploads()
    page.open()
    ada.says('send me the clip')
    open_chat(page, ada)
    page.wait_for(chat_shows('send me the clip'))
    page.click(COMPOSER)
    stage_file(page, 'clip.mp4', megabytes=20)
    page.click(COMPOSER)
    page.type_fast('the clip')
    page.key('Enter')
    page.wait_for(f'!!({message_with("the clip")}) && ({message_with("the clip")}).hasAttribute("data-pending") === false', ARRIVAL_MS)
    # 20 MB through the page, the daemon and the server takes a few seconds, and several times that on a busy machine.
    until(page, contact_has(ada, 'attachments'), 'the contact to receive the video', 3 * ARRIVAL_MS)
    got = ada.sent('attachments')[0]
    assert [(a['file_name'], a['content_type'], a['size']) for a in got['attachments']] == [('clip.mp4', 'video/mp4', 20 * 1024 * 1024)], got
    page.expect(f'!document.body.textContent.includes("too large")', 'the app refused the file')


@journey(backend='daemon')
def typing_in_the_composer_tells_the_contact_and_stops_when_the_draft_is_emptied(page, world):
    """We start typing in a chat: the contact is sent a typing indicator; when we empty the field, they are sent that we stopped."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello')
    open_chat(page, ada)
    page.wait_for(chat_shows('hello'))
    page.click(COMPOSER)
    page.type('abc')
    until(page, lambda: any(m['typing'] == 'started' for m in ada.sent('typing')), 'the contact to be told we are typing')
    page.key('a', ['ctrl'])
    page.key('BackSpace')
    until(page, lambda: any(m['typing'] == 'stopped' for m in ada.sent('typing')), 'the contact to be told we stopped')


@journey(backend='daemon')
def opening_a_chat_sends_read_receipts_for_the_messages_in_it_and_tells_our_phone(page, world):
    """Two messages wait unread; we open the chat: the contact is sent a read receipt naming both, and our phone is told they were read (the read sync), so its badge clears."""
    ada = world.contact('Ada')
    world.phone()
    page.open()
    first = ada.says('one')
    second = ada.says('two')
    wait_for_row(page, ada)
    page.wait_for(f'({row_of(ada)}).getAttribute("aria-label").includes("unread")', ARRIVAL_MS)
    open_chat(page, ada)
    page.wait_for(chat_shows('two'))
    until(page, lambda: any(r['type'] == 'read' and {first, second} <= set(r['timestamps']) for r in ada.receipts()), 'the contact to receive a read receipt for both messages')
    until(page, lambda: any(k['kind'] == 'read' for m in world.phone_sent('sync_kinds') for k in m['sync_kinds'] if isinstance(k, dict)), 'our phone to be told the messages were read')
    reads = [k for m in world.phone_sent('sync_kinds') for k in m['sync_kinds'] if isinstance(k, dict) and k['kind'] == 'read']
    assert {first, second} <= {t for k in reads for t in k['timestamps']}, reads
    page.wait_for(f'!({row_of(ada)}).getAttribute("aria-label").includes("unread")')


@journey(backend='daemon')
def a_mention_picked_in_a_group_reaches_the_members_as_a_mention(page, world):
    """In a group we type @ and pick a member: our message shows the mention, and the members receive the text with a mention range naming that member."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    club = world.group('Book club', ada, [bo])
    page.open()
    club.says(ada, 'welcome')
    open_group(page, 'Book club')
    page.wait_for(chat_shows('welcome'))
    page.click(COMPOSER)
    page.type('hi @')
    page.wait_for('!!document.querySelector("[role=listbox]")', ARRIVAL_MS)
    page.key('Tab')
    page.wait_for(f'document.querySelector({COMPOSER!r}).value.length > 4')
    page.type_fast('see you')
    page.key('Enter')
    page.wait_for(f'!!({message_with("see you")}) && ({message_with("see you")}).hasAttribute("data-pending") === false', ARRIVAL_MS)
    page.expect(f'!!({message_with("see you")}).querySelector("[class*=_mention_]")', 'the message does not show a mention')
    until(page, lambda: any(m.get('body_ranges') for m in bo.sent('text')), 'a member to receive the mention')
    got = [m for m in bo.sent('body_ranges') if m['text'].endswith('see you')][0]
    assert got['body_ranges'][0]['mention'] in (ada.aci, bo.aci), got


@journey(backend='daemon')
def a_reaction_from_the_hover_bar_reaches_the_contact_and_can_be_taken_back(page, world):
    """We react to the contact's message from its hover bar: the reaction shows on the message and the contact receives it naming their message; reacting again with the same emoji takes it back, and they receive the removal."""
    ada = world.contact('Ada')
    page.open()
    theirs = ada.says('big news')
    open_chat(page, ada)
    page.wait_for(chat_shows('big news'))
    react = f'{HOVER_BAR} button[aria-label="React with 👍"]'
    page.hover(hover_target(page, 'big news'))
    page.wait_for(f'!!document.querySelector({react!r})')
    page.click(react)
    until(page, contact_has(ada, 'reaction'), 'the contact to receive the reaction')
    reaction = ada.sent('reaction')[0]['reaction']
    assert (reaction['emoji'], reaction['remove'], reaction['target_timestamp'], reaction['target_author']) == ('👍', False, theirs, ada.aci), reaction
    page.wait_for('!!document.querySelector("[data-reaction=\\"👍\\"]")', ARRIVAL_MS)
    page.hover(COMPOSER)
    page.hover(hover_target(page, 'big news'))
    page.wait_for(f'!!document.querySelector({react!r})')
    page.click(react)
    until(page, lambda: any(m['reaction']['remove'] for m in ada.sent('reaction')), 'the contact to receive the removal')
    page.wait_for('!document.querySelector("[data-reaction=\\"👍\\"]")', ARRIVAL_MS)


# The newest message of the open chat is fully inside the list's visible area.
LAST_IN_VIEW = f"""(() => {{
  const all = document.querySelectorAll({MESSAGE!r});
  const m = all[all.length - 1].getBoundingClientRect();
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  return m.top >= s.top - 1 && m.bottom <= s.bottom + 1;
}})()"""


@journey(backend='daemon', motion=True)
def sending_in_a_long_daemon_chat_shows_the_message_with_no_further_input(page, world):
    """A chat long enough to scroll, read to its end: type and send; the new message is fully in view within a short time (the real send, the echo and the receipt included) and stays there."""
    ada = world.contact('Ada')
    page.open()
    for n in range(1, 41):
        ada.says(f'history {n}')
    open_chat(page, ada)
    page.wait_for(chat_shows('history 40'), ARRIVAL_MS)
    page.wait_for(f'{DISTANCE} < 3')
    page.click(COMPOSER)
    page.type_fast('a message that must be seen')
    page.key('Enter')
    page.wait_for(f'!!({message_with("a message that must be seen")}) && {LAST_IN_VIEW}', 2500)
    page.expect_stays(LAST_IN_VIEW, 1500)
    until(page, contact_has_received(ada, 'a message that must be seen'), 'the contact to receive the message')
    page.wait_for(f'({message_with("a message that must be seen")}).hasAttribute("data-pending") === false', ARRIVAL_MS)
    page.expect_stays(f'{LAST_IN_VIEW} && {DISTANCE} < 3', 1000)


@journey(backend='daemon')
def deleting_a_message_for_me_removes_it_here_and_tells_our_phone(page, world):
    """From the message menu we choose Delete for me on the contact's message and confirm: it leaves the chat, the contact is told nothing, and our phone is sent a delete-for-me sync."""
    ada = world.contact('Ada')
    world.phone()
    page.open()
    ada.says('keep this')
    ada.says('lose this')
    open_chat(page, ada)
    page.wait_for(chat_shows('lose this'))
    open_message_menu(page, 'lose this')
    choose(page, 'Delete for me')
    confirm(page, 'Delete for me')
    page.wait_for(chat_shows('lose this', 0), ARRIVAL_MS)
    page.expect(chat_shows('keep this'), 'the other message went too')
    until(page, lambda: bool(world.phone_sent('sync_kinds') and any('deleteForMe' in m['sync_kinds'] for m in world.phone_sent('sync_kinds'))), 'our phone to be sent the delete-for-me sync')
    assert not ada.sent('delete'), 'the contact was sent a delete for everyone'
