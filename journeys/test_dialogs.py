import json
import subprocess
import sys
from pathlib import Path

from common import stage_file, drop_connection, forget_expected_errors, TUI_SETTINGS, COMPOSER, IN_COMPOSER, SCROLLER, fill, click_menu_item, click_text, deliver_and_find, deliver_voice_note, emit, forget_expected_send_failures, is_current, open_conversation, open_menu, quiet, select_space, send, settle
from harness import Gdk, journey, pump

SHOTS = Path(__file__).parent / 'shots'
NEW_MESSAGE = '[data-snowdrop=sidebar-header] button[aria-label="New message"]'
SETTINGS = '[data-snowdrop=user-panel] button[aria-label="Settings"]'


def returns_focus_to(page, button):
    """Clicks `button`, waits for the dialog, closes it with Esc: focus must be back on `button`."""
    page.click(button)
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.activeElement === document.querySelector({button!r})')


@journey()
def dialog_returns_focus_to_its_button(page):
    """A dialog opened from a button gives focus back to that button when Esc closes it."""
    returns_focus_to(page, NEW_MESSAGE)
    returns_focus_to(page, SETTINGS)


@journey()
def replaced_dialog_returns_focus_to_the_first_opener(page):
    """New message, then New group inside it (one dialog replaces the other): closing the second gives focus back to the New message button, not to the page."""
    page.click(NEW_MESSAGE)
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] [role=option], [role=dialog] [cmdk-item]', 'New group')
    page.wait_for('/group/i.test(document.querySelector("[role=dialog]")?.getAttribute("aria-label") ?? document.querySelector("[role=dialog]")?.textContent ?? "") && !document.querySelector("[role=dialog] [cmdk-item]")', 5000)
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.activeElement === document.querySelector({NEW_MESSAGE!r})')
    page.expect_stays(f'document.activeElement === document.querySelector({NEW_MESSAGE!r})', 500)


@journey()
def palette_command_dialog_returns_focus_to_what_had_it(page):
    """From a message: Ctrl+K, a command that opens a dialog (Open settings), Esc: focus goes back to that message, not to <body> or the composer (the palette that held it is gone)."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast('>open settings')
    page.key('Enter')
    page.wait_for('/settings/i.test(document.querySelector("[role=dialog]")?.getAttribute("aria-label") ?? "") || !!document.querySelector("[data-snowdrop=settings]")', 5000)
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(is_current(0))
    page.expect_stays(is_current(0), 500)


@journey()
def message_menu_dialog_returns_focus_to_the_message(page):
    """On a message: Ctrl+Enter, "Delete for me" from the menu, Esc on the question: focus is back on the message the menu was opened from."""
    open_conversation(page, 'dm-priya')
    send(page, 'menu then dialog')
    page.key('Escape')
    page.wait_for(is_current(0))
    row = f'[data-message-id="{page.eval("document.activeElement.getAttribute(\'data-message-id\')")}"]'
    page.key('Enter', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    click_text(page, '[role=menu] [role=menuitem]', 'Delete for me')
    page.wait_for('!!document.querySelector("[role=dialog], [role=alertdialog]")')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog], [role=alertdialog]")')
    page.wait_for(f'document.activeElement === document.querySelector({row!r})', 2000)  # focus back on the message


DETAILS_TEXT = 'document.querySelector("[role=dialog]")?.textContent ?? ""'


def open_details_of_current(page):
    """Ctrl+Enter on the focused message, "Message details" from its menu."""
    page.key('Enter', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=menu]")')
    click_text(page, '[role=menu] [role=menuitem]', 'Message details')
    page.wait_for('!!document.querySelector("[role=dialog]")')


@journey()
def message_details_for_our_message_and_for_one_from_someone_else(page):
    """Message details opens on every normal message: ours shows when it was sent, who it went to and its file (name, type, size); one from Priya shows when it was sent and received, and that it is from her."""
    open_conversation(page, 'dm-priya')
    stage_file(page, 'p.png', image=True)
    send(page, 'with a picture')
    page.key('Escape')
    page.wait_for(is_current(0))
    open_details_of_current(page)
    ours = page.eval(DETAILS_TEXT)
    page.shot(SHOTS / 'message-details-own.png')
    for want in ('Sent', 'Priya Castellan', 'Files', 'p.png', 'image/png'):
        assert want in ours, f'our message\'s details lack {want!r}: {ours!r}'
    # Who it went to, under how far it got: the demo's delivery receipt can arrive before the details open.
    assert any(heading in ours for heading in ('Sent to', 'Delivered to', 'Read by')), f'our message\'s details do not say who it went to: {ours!r}'
    assert 'Received' not in ours and 'From' not in ours, f'our message\'s details show what only a received message has: {ours!r}'
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(is_current(0))
    page.key('ArrowUp')
    page.wait_for(is_current(1))
    open_details_of_current(page)
    theirs = page.eval(DETAILS_TEXT)
    page.shot(SHOTS / 'message-details-incoming.png')
    for want in ('Sent', 'Received', 'From', 'Priya Castellan'):
        assert want in theirs, f'a received message\'s details lack {want!r}: {theirs!r}'
    assert 'Sent to' not in theirs and 'Read by' not in theirs, f'a received message\'s details show recipients: {theirs!r}'
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')


@journey()
def alt_arrow_in_settings_leaves_the_open_chat(page):
    """Settings open over a chat: Alt+Down does not switch the chat behind the dialog."""
    open_conversation(page, 'dm-priya')
    opened = page.eval('__journey.state().selected')
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    settle(page, 300)
    page.key('ArrowDown', ['alt'])
    settle(page, 700)
    page.expect(f'__journey.state().selected === {opened!r}', 'Alt+Down changed the chat behind Settings')


@journey()
def request_answered_on_the_phone_under_an_open_dialog(page):
    """Block or Delete on a message request asks first; the phone accepts the request meanwhile: the question goes with the bar, and focus goes to the fallback (what had it before, else the composer), not the page."""
    conversation = page.eval('__journey.conversationId("request-dm")')
    page.click(f'[data-conversation-id="{conversation}"]')
    page.wait_for('!!document.querySelector("[data-snowdrop=message-request]")')
    click_text(page, '[data-snowdrop=message-request] button', 'Delete')
    page.wait_for('!!document.querySelector("[role=alertdialog], [role=dialog]")')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'accept', 'at': 4000000000000})
    page.wait_for(f'!document.querySelector("[role=alertdialog], [role=dialog]") && !!document.querySelector({COMPOSER!r})')
    settle(page, 500)
    page.expect('document.activeElement !== document.body', 'focus fell to the page when the request was answered under its dialog')


@journey()
def dialogs_of_a_message_close_when_it_is_deleted_for_everyone(page):
    """The delete question or Message details is open on a message; the sender deletes it for everyone from another device: the dialog goes with the message, and focus is not left on the page (M15)."""
    open_conversation(page, 'dm-priya')
    conversation = page.eval('__journey.conversationId("dm-priya")')
    dialog = 'document.querySelector("[role=alertdialog], [role=dialog]")'
    for text, open_dialog in (
        ('delete question', lambda: page.key('Delete')),
        ('details question', lambda: (page.key('Enter', ['ctrl']), page.wait_for('!!document.querySelector("[role=menu]")'),
                                      click_text(page, '[role=menu] [role=menuitem]', 'Message details'))),
    ):
        send(page, text)
        page.key('Escape')
        page.wait_for(is_current(0))
        author, _, sent = page.eval('document.activeElement.getAttribute("data-message-id")').rpartition(':')
        open_dialog()
        page.wait_for(f'!!{dialog}')
        emit(page, 'messageDeleted', {'conversationId': conversation, 'authorId': author, 'targetSentAt': int(sent)})
        page.wait_for(f'!{dialog}')
        settle(page, 500)
        page.expect('document.activeElement !== document.body', f'focus fell to the page when the {text} dialog closed under it')


@journey()
def settings_nav_item_with_focus_hides_when_the_window_narrows(page):
    """Settings open with focus on a section of its nav and a page showing; the window narrows below 760 px, where a page shows without the nav: focus goes to the page's heading, not the page (M15)."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Appearance')
    page.wait_for('document.activeElement?.getAttribute("data-page-id") === "appearance"')
    page.resize(630, 800)
    settle(page, 500)
    page.expect('document.activeElement?.hasAttribute("data-page-heading") === true', 'focus did not go to the page heading')


DIALOG = '!!document.querySelector("[role=dialog]")'
REVIEW = '[...document.querySelectorAll("[data-snowdrop=message] button")].some((b) => b.textContent.trim() === "Review safety number")'


def send_to_annika(page, text):
    """Sends to Annika, whose changed key refuses the message a moment after it is sent."""
    page.eval('__journey.setSendDelay(500)')
    open_conversation(page, 'dm-annika')
    page.click(COMPOSER)
    page.type_fast(text)
    page.key('Enter')
    page.wait_for('!!document.querySelector("[data-snowdrop=message][data-pending]")')


@journey()
def a_failed_send_opens_the_safety_number_dialog_when_the_user_is_idle(page):
    """Send to Annika (her safety number changed) and do nothing: when the send fails, the Safety Number Changes dialog opens by itself."""
    send_to_annika(page, 'hello')
    page.wait_for(DIALOG, 5000)
    forget_expected_send_failures(page)


@journey()
def a_failed_send_does_not_take_focus_from_typing(page):
    """Send to Annika and keep typing the next message: when the send fails, no dialog opens over it and focus stays in the composer with the text intact; the failed message says so and still offers Review safety number."""
    send_to_annika(page, 'hello')
    page.type('and more')
    page.wait_for(REVIEW, 5000)
    quiet(page)
    page.expect_stays('!document.querySelector("[role=dialog]")', 800)
    page.expect(f'{IN_COMPOSER} && document.querySelector({COMPOSER!r}).value === "and more"', 'focus or the typed text was taken')
    forget_expected_send_failures(page)


@journey()
def new_group_made_inside_a_space_opens_in_home(page):
    """In the Family space, New message (from the palette) then New group (no members, a name): the group is made in Home, so Home is shown with the new group open and selected."""
    select_space(page, 'Family')
    page.wait_for('!!document.querySelector("[data-snowdrop=sidebar] [data-conversation-id]")')
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast('>new message')
    page.key('Enter')
    page.wait_for('[...document.querySelectorAll("[role=dialog] [role=option], [role=dialog] [cmdk-item]")].some((e) => e.textContent.trim() === "New group")', 5000)
    click_text(page, '[role=dialog] [role=option], [role=dialog] [cmdk-item]', 'New group')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Next without members")')
    click_text(page, '[role=dialog] button', 'Next without members')
    page.wait_for('document.activeElement?.matches("[role=dialog] input")')
    page.type_fast('Weekend plans')
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=dialog]")')
    quiet(page)
    page.expect('document.querySelector("[data-snowdrop=rail] [aria-current=page]")?.getAttribute("aria-label").startsWith("Home")', 'the new group did not open in Home')
    page.expect('document.querySelector("[data-snowdrop=sidebar] [data-selected] [data-conversation-id]")?.getAttribute("aria-label").startsWith("Weekend plans")', 'the new group is not the selected chat')


REQUEST_BAR = '[data-snowdrop=message-request]'
FOCUS_ON_PAGE = 'document.activeElement !== document.body'


def open_request(page):
    conversation = page.eval('__journey.conversationId("request-dm")')
    page.click(f'[data-conversation-id="{conversation}"]')
    page.wait_for(f'!!document.querySelector({REQUEST_BAR!r})')
    return conversation


def focus_bar_button(page, text):
    page.eval(f'([...document.querySelectorAll("{REQUEST_BAR} button")].find((b) => b.textContent.trim() === {text!r}).focus(), 1)')
    page.wait_for(f'document.activeElement.textContent.trim() === {text!r}')


@journey()
def request_accepted_on_the_phone_under_its_focused_accept_button(page):
    """Tab has put focus on Accept in a message request; the phone accepts it meanwhile: the bar goes, and focus is not left on the page (M15)."""
    conversation = open_request(page)
    focus_bar_button(page, 'Accept')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'accept', 'at': 4000000000000})
    page.wait_for(f'!document.querySelector({REQUEST_BAR!r})')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the phone accepted the request under its focused Accept button')


@journey()
def request_blocked_on_the_phone_under_its_focused_block_button(page):
    """Focus is on Block in a message request; the phone blocks it meanwhile (the bar becomes the blocked bar, which has no Block): focus is not left on the page (M15)."""
    conversation = open_request(page)
    focus_bar_button(page, 'Block')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'block', 'at': 4000000000000})
    page.wait_for(f'document.querySelector({REQUEST_BAR!r})?.getAttribute("data-state") === "blocked"')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the phone blocked the request under its focused Block button')


@journey()
def deleting_a_request_from_its_bar_keeps_focus_off_the_page(page):
    """Delete on a message request, confirmed: the chat is gone and unselected; focus goes to the neighbouring row of the conversation list, as when the phone deletes it, not the page (M15)."""
    conversation = open_request(page)
    rows = 'JSON.stringify([...document.querySelectorAll("[data-snowdrop=conversation-list] [data-row-id]")].map((r) => r.getAttribute("data-row-id")))'
    before = json.loads(page.eval(rows))
    click_text(page, f'{REQUEST_BAR} button', 'Delete')
    page.wait_for('!!document.querySelector("[role=alertdialog], [role=dialog]")')
    click_text(page, '[role=alertdialog] button, [role=dialog] button', 'Delete')
    page.wait_for(f'!document.querySelector({REQUEST_BAR!r})')
    quiet(page)
    after = [r for r in before if r != conversation]
    at = before.index(conversation)
    neighbour = before[at + 1] if at + 1 < len(before) else before[at - 1]
    assert neighbour in after
    page.expect(f'document.activeElement?.closest("[data-snowdrop=conversation-list] [data-row-id]")?.getAttribute("data-row-id") === {neighbour!r}', 'focus is not on the row next to the deleted request after Delete was confirmed')


def group_details(page, key):
    """Opens a group and returns what a phone-side update of it has to repeat: its id, title, members and our id."""
    conversation = open_conversation(page, key)
    if not page.eval('!!document.querySelector("[data-snowdrop=members]")'):
        page.click('[data-snowdrop=member-toggle]')
    page.wait_for('!!document.querySelector("[data-snowdrop=member-row]")')
    members = page.eval('[...document.querySelectorAll("[data-snowdrop=member-row]")].map((e) => e.getAttribute("data-member-id"))')
    me = page.eval('__journey.state().selfId')
    title = page.eval(f'__journey.state().conversations.find((c) => c.key === {key!r}).title')
    return conversation, title, members, me


def update_group(page, details, admins, rules, **more):
    """The phone changes the group: who its admins are, its rules, and anything else (`left`)."""
    conversation, title, members, _ = details
    emit(page, 'conversationUpdated', {
        'id': conversation, 'kind': 'group', 'title': title, 'memberIds': members, 'adminIds': admins,
        'expireTimerSec': 0, 'lastActivityAt': 4000000000000,
        'permissions': {'addMember': 'every-member', 'editDetails': 'every-member', 'sendMessages': 'every-member', **rules}, **more,
    })


@journey()
def group_made_admin_only_under_a_focused_composer(page):
    """Typing in a group's composer; another admin makes the group admins-only (you are not one): the composer gives way to the notice, and focus is not left on the page (M15)."""
    details = group_details(page, 'allotment')
    members, me = details[2], details[3]
    page.click(COMPOSER)
    page.type_fast('half a thought')
    update_group(page, details, [m for m in members if m != me][:1], {'sendMessages': 'only-admins'})
    page.wait_for('!!document.querySelector("[data-state=announcement]")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the composer was replaced by the announcement notice')


@journey()
def group_left_on_another_device_under_a_focused_composer(page):
    """Typing in a group's composer; you leave the group on the phone: the composer gives way to the left notice, and focus is not left on the page (M15)."""
    details = group_details(page, 'allotment')
    page.click(COMPOSER)
    page.type_fast('half a thought')
    update_group(page, details, [], {}, left=True)
    page.wait_for('!!document.querySelector("[data-state=left]")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the composer was replaced by the left notice')


@journey()
def chat_blocked_on_the_phone_under_a_focused_composer(page):
    """Typing in a direct chat's composer; the phone blocks that person: the composer gives way to the blocked bar, and focus is not left on the page (M15)."""
    conversation = open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type_fast('half a thought')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'block', 'at': 4000000000000})
    page.wait_for(f'document.querySelector({REQUEST_BAR!r})?.getAttribute("data-state") === "blocked"')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the composer was replaced by the blocked bar')


def block_on_the_phone(page, key):
    conversation = page.eval(f'__journey.conversationId({key!r})')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'block', 'at': 4000000000000})
    page.wait_for(f'document.querySelector({REQUEST_BAR!r})?.getAttribute("data-state") === "blocked"')
    quiet(page)


FAILED_ACTIONS = '[...document.querySelectorAll("[data-snowdrop=message] button")].map((b) => b.textContent.trim()).filter((t) => ["Retry", "Review safety number", "Delete"].includes(t)).join()'


@journey()
def a_failed_send_offers_no_retry_once_the_chat_is_blocked(page):
    """A send to Annika fails over her changed safety number; the phone then blocks her: nothing can be sent to a blocked chat (M1), so the failed message keeps only Delete, not Retry (or Review safety number, whose Send anyway retries it); when she is unblocked they come back."""
    send_to_annika(page, 'hello')
    page.wait_for(DIALOG, 5000)
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    forget_expected_send_failures(page)
    page.expect(f'{FAILED_ACTIONS} === "Review safety number,Retry,Delete"', 'the failed message does not offer Retry before the block')
    block_on_the_phone(page, 'dm-annika')
    page.expect(f'{FAILED_ACTIONS} === "Delete"', 'a blocked chat still offers Retry or Review safety number on a failed message')
    emit(page, 'messageRequestResponse', {'conversationId': page.eval('__journey.conversationId("dm-annika")'), 'answer': 'unblockAndAccept', 'at': 4000000001000})
    page.wait_for(f'!!document.querySelector({COMPOSER!r})')
    page.wait_for(f'{FAILED_ACTIONS} === "Review safety number,Retry,Delete"', 3000)


@journey()
def edit_closes_when_the_chat_is_blocked_on_the_phone(page):
    """Your message is open in the inline editor with text typed; the phone blocks that person: an edit is sent to them like a message, so the editor goes with the composer (M1), not left to save into the blocked chat."""
    open_conversation(page, 'dm-priya')
    send(page, 'to be edited')
    page.key('ArrowUp')
    page.wait_for('document.activeElement?.matches("[data-snowdrop=message] textarea")')
    page.type_fast(' more')
    block_on_the_phone(page, 'dm-priya')
    settle(page, 300)
    page.expect('!document.querySelector("[data-snowdrop=message] textarea")', 'the editor is still open in a blocked chat')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the editor closed under the user')


@journey()
def delete_for_everyone_question_closes_when_the_chat_is_blocked_on_the_phone(page):
    """Delete for everyone is asking about your message; the phone blocks that person: the delete is sent to them (M1), so the question goes with the permission, not left to confirm into the blocked chat."""
    open_conversation(page, 'dm-priya')
    send(page, 'to be deleted')
    page.key('Escape')
    page.key('Delete')
    page.wait_for('!!document.querySelector("[role=alertdialog], [role=dialog]")')
    block_on_the_phone(page, 'dm-priya')
    settle(page, 300)
    page.expect('!document.querySelector("[role=alertdialog], [role=dialog]")', 'the question is still open in a blocked chat')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the question closed under the user')


@journey()
def reaction_picker_closes_when_the_chat_is_blocked_on_the_phone(page):
    """The reaction picker is open on your message; the phone blocks that person: a reaction is sent to them (M1), so the picker goes with the permission, focus is not left on the page, and it does not come back by itself when they are unblocked."""
    conversation = open_conversation(page, 'dm-priya')
    send(page, 'to be reacted to')
    page.key('Escape')
    page.key('+')
    page.wait_for('!!document.querySelector("[role=dialog]")')
    block_on_the_phone(page, 'dm-priya')
    page.wait_for('!document.querySelector("[role=dialog]")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the reaction picker closed under the user')
    emit(page, 'messageRequestResponse', {'conversationId': conversation, 'answer': 'unblockAndAccept', 'at': 4000000001000})
    page.wait_for(f'!!document.querySelector({COMPOSER!r})')
    page.expect_stays('!document.querySelector("[role=dialog]")', 300)


def open_group_dialog(page, action, dialog):
    """From the group's details popover (its name in the chat header), the action that opens `dialog`."""
    page.click('[data-snowdrop=chat-header] h1 button')
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', action)
    page.wait_for(f'[...document.querySelectorAll("[role=dialog], [role=alertdialog]")].some((d) => d.textContent.includes({dialog!r}))')


TOAST = '[data-sonner-toast]'


@journey()
def edit_group_closes_when_you_lose_the_right_to_change_it(page):
    """Edit group is open; meanwhile you stop being an admin of a group only admins may edit: the dialog closes with a short notice instead of refusing later, and focus is not left on the page (M15)."""
    details = group_details(page, 'allotment')
    members, me = details[2], details[3]
    update_group(page, details, [me], {})
    open_group_dialog(page, 'Edit group', 'Group name')
    update_group(page, details, [m for m in members if m != me][:1], {'editDetails': 'only-admins'})
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.querySelector({TOAST!r})?.textContent.includes("You can no longer change this group")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the Edit group dialog closed under the user')


@journey()
def leave_group_closes_when_you_already_left_on_the_phone(page):
    """Leave group is asking; meanwhile you leave on the phone: the dialog closes with a short notice (there is nothing left to leave), and focus is not left on the page (M15)."""
    details = group_details(page, 'allotment')
    open_group_dialog(page, 'Leave group', 'You will no longer be able to send')
    update_group(page, details, [], {}, left=True)
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for(f'document.querySelector({TOAST!r})?.textContent.includes("no longer in this group")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the Leave group dialog closed under the user')


def open_annika_safety_number(page):
    open_conversation(page, 'dm-annika')
    page.wait_for('[...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "View Safety Number")')
    click_text(page, 'button', 'View Safety Number')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Mark as verified")')


@journey()
def marking_verified_keeps_focus_in_the_safety_number_dialog(page):
    """Verify Safety Number open on Annika (whose key changed), Mark as verified: the dialog stays and focus stays inside it, on its button, not on the page."""
    open_annika_safety_number(page)
    click_text(page, '[role=dialog] button', 'Mark as verified')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Clear verification")')
    quiet(page)
    page.expect('document.activeElement?.closest("[role=dialog]") !== null', 'focus left the dialog when the safety number was marked verified')




@journey()
def marking_verified_from_a_group_leaves_that_chats_unread_alone(page):
    """Three messages from Mum wait unread in her chat; from the allotment group's member menu you open her safety number and mark it verified: the line goes into her chat, but her messages stay unread (reading sends receipts and a read sync; a line written by hand does not), as when the phone verifies."""
    mum = page.eval('__journey.conversationId("dm-mum")').split(':', 1)[1]
    group_details(page, 'allotment')
    page.eval('__journey.deliver({ conversation: "dm-mum", count: 3, text: "waiting" })')
    page.wait_for('__journey.state().conversations.find((c) => c.key === "dm-mum").unread === 3')
    open_menu(page, f'[data-snowdrop=member-row][data-member-id="{mum}"]')
    click_menu_item(page, 'View safety number')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Mark as verified")')
    click_text(page, '[role=dialog] button', 'Mark as verified')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Clear verification")')
    quiet(page)
    page.expect('__journey.state().conversations.find((c) => c.key === "dm-mum").unread === 3', 'a verification marked from elsewhere cleared the unread')


@journey()
def accepting_a_request_then_opening_another_chat_does_not_take_focus(page):
    """Accept is pressed on a message request and another chat is clicked straight away; when the accept completes focus stays where the click put it (the chat's row), not moved into the composer of the chat now open (M15: focus the user put elsewhere is never taken)."""
    page.eval('__journey.setAnswerDelay(700)')
    conversation = open_request(page)
    click_text(page, f'{REQUEST_BAR} button', 'Accept')
    other = page.eval('__journey.conversationId("dm-priya")')
    page.click(f'[data-conversation-id="{other}"]')
    page.wait_for(f'__journey.state().selected === {other!r}')
    page.wait_for(f'!document.querySelector("[data-conversation-id=\\"{conversation}\\"]").closest("li").hasAttribute("data-request")', 5000)
    quiet(page)
    settle(page, 200)
    page.expect(f'!({IN_COMPOSER})', "focus went into the other chat's composer")




@journey()
def unblocking_in_settings_keeps_focus_inside_settings(page):
    """A chat blocked from its row menu; Settings > Privacy, Unblock and confirm: the entry goes and Settings stays open, so focus stays inside it, not on a row of the list behind it."""
    conversation = open_conversation(page, 'dm-priya')
    open_menu(page, f'[data-conversation-id="{conversation}"]')
    click_menu_item(page, 'Block')
    page.wait_for('!!document.querySelector("[role=alertdialog], [role=dialog]")')
    click_text(page, '[role=alertdialog] button, [role=dialog] button', 'Block')
    page.wait_for(f'document.querySelector({REQUEST_BAR!r})?.getAttribute("data-state") === "blocked"')
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Privacy & security')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => /^Unblock/.test(b.getAttribute("aria-label") || ""))')
    page.eval('([...document.querySelectorAll("[role=dialog] button")].find((b) => /^Unblock/.test(b.getAttribute("aria-label") || "")).focus(), 1)')
    page.key('Enter')
    page.wait_for('!!document.querySelector("[role=alertdialog]") || document.querySelectorAll("[role=dialog]").length > 1')
    page.key('Enter')
    page.wait_for(f'!!document.querySelector({COMPOSER!r})')
    quiet(page)
    page.expect('!!document.querySelector("[role=dialog]")', 'Settings closed')
    page.expect('document.activeElement?.closest("[role=dialog]") !== null', 'focus left Settings for the list behind it after Unblock')


INTRO_COUNT = 'window.__intro'


def open_settings_page(page, name):
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', name)
    quiet(page)


def focus_button(page, text):
    """Focuses the dialog button whose text is `text`, as Tab would."""
    page.eval(f'const b = [...document.querySelectorAll("[role=dialog] button")].find((e) => e.textContent.trim() === {text!r}); b.scrollIntoView(); b.focus(); return 1')


@journey()
def reset_all_keybinds_keeps_focus_off_the_page(page):
    """Settings > Keybinds with one shortcut changed: Reset all (from the keyboard) leaves nothing to reset, so the button goes inert; focus must stay in Settings, not fall to the page (M15, a working button keeps focus)."""
    open_settings_page(page, 'Keybinds')
    page.eval('const b = document.querySelector("[aria-label^=\\"Shortcut for Open settings:\\"]"); b.scrollIntoView(); b.focus(); return 1')
    page.key('Enter')
    page.key('j', ['ctrl', 'alt'])
    page.wait_for('!!document.querySelector("[aria-label=\\"Reset Open settings to default\\"]")')
    focus_button(page, 'Reset all')
    page.key('Enter')
    # Reset all asks first (T21): the question has Cancel focused; the answer is a keyboard Enter on its Reset all.
    page.wait_for('!!document.querySelector("[role=alertdialog]")')
    page.shot(SHOTS / 'reset-all-keybinds-confirm.png')
    page.eval('const b = [...document.querySelectorAll("[role=alertdialog] button")].find((e) => e.textContent.trim() === "Reset all"); b.focus(); return 1')
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=alertdialog]") && !document.querySelector("[aria-label=\\"Reset Open settings to default\\"]")')
    quiet(page)
    page.expect('document.activeElement !== document.body', 'focus fell to the page when Reset all had nothing left to reset')


@journey()
def saving_the_profile_keeps_focus_off_the_page(page):
    """Settings > My profile, a field edited, Save from the keyboard: the draft is clean again, so Save goes inert; focus must stay in Settings, not fall to the page (M15)."""
    open_settings_page(page, 'My profile')
    page.eval('const f = [...document.querySelectorAll("[role=dialog] input")].find((i) => i.getAttribute("aria-label") !== "Search settings" && i.type === "text"); f.focus(); return 1')
    page.type_fast('x')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Save" && !b.disabled)')
    page.shot(SHOTS / 'profile-unsaved-bar.png')
    focus_button(page, 'Save')
    page.key('Enter')
    # Nothing left to save: the unsaved-changes bar, and Save with it, goes (T20).
    page.wait_for('![...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Save")')
    quiet(page)
    page.expect('document.activeElement !== document.body', 'focus fell to the page when Save had nothing left to save')


@journey()
def resetting_plugin_settings_keeps_focus_off_the_page(page):
    """A plugin's settings dialog (over Settings > Plugins) with a setting changed: Reset to defaults from the keyboard (confirmed in its alertdialog, T21) leaves nothing customised, so the button goes inert; focus must stay in the dialog, not fall to the page (M15)."""
    open_settings_page(page, 'Plugins')
    page.eval('const b = document.querySelector("[role=dialog] button[aria-label=\\"Clear URLs settings\\"]"); b.scrollIntoView(); b.focus(); return 1')
    page.key('Enter')
    page.wait_for('[...document.querySelectorAll("[role=dialog]")].some((d) => d.textContent.includes("Reset to defaults"))')
    quiet(page)
    page.eval('const d = [...document.querySelectorAll("[data-modal-dialog][data-state=open]")].pop(); d.querySelector("input").focus(); return 1')
    page.key(' ')
    page.wait_for('[...document.querySelectorAll("button")].some((b) => b.textContent.includes("Reset to defaults") && !b.disabled)')
    page.eval('const b = [...document.querySelectorAll("button")].find((e) => e.textContent.includes("Reset to defaults")); b.focus(); return 1')
    page.key('Enter')
    # It asks first (T21), with Cancel focused: Tab to Reset and confirm from the keyboard.
    page.wait_for('document.activeElement && document.activeElement.textContent.trim() === "Cancel" && !!document.activeElement.closest("[role=alertdialog]")')
    page.key('Tab')
    page.wait_for('document.activeElement && document.activeElement.textContent.trim() === "Reset"')
    page.key('Enter')
    page.wait_for('!document.querySelector("[role=alertdialog]")')
    page.wait_for('[...document.querySelectorAll("button")].some((b) => b.textContent.includes("Reset to defaults") && (b.disabled || b.getAttribute("aria-disabled") === "true"))')
    quiet(page)
    page.expect('document.activeElement !== document.body', 'focus fell to the page when Reset to defaults had nothing left to reset')


@journey()
def dialog_opened_over_a_dropdown_menu_leaves_no_menu_open_behind_focus(page):
    """The composer's More options menu is open and Ctrl+K opens the switcher over it: the menu closes first, as a context menu does; Esc on the switcher returns focus to More options with no menu open."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.eval('const b = document.querySelector("[data-snowdrop=composer-input]").closest("form, [data-snowdrop=composer]").querySelector("button[aria-label=\\"More options\\"]"); b.focus(); return 1')
    page.key('Enter')
    page.wait_for('!!document.querySelector("[role=menu]")')
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[data-modal-dialog][data-state=open]")')
    quiet(page)
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-modal-dialog][data-state=open]")')
    quiet(page)
    page.expect('!document.querySelector("[role=menu]")', 'a menu is still open behind the dialog')
    page.expect('document.activeElement?.getAttribute("aria-label") === "More options"', 'focus did not return to the menu trigger')


@journey()
def dialog_closing_over_two_drawers_keeps_focus_in_the_top_one(page):
    """Narrow window, navigation drawer open, Ctrl+Shift+M opens the member drawer over it, a member card's Block asks first; Esc on the question: focus must be in the member drawer on top, not in the navigation drawer behind it (M15)."""
    open_conversation(page, 'allotment')
    page.resize(630, 800)
    quiet(page, 10)
    page.eval('const h = document.querySelector("[data-snowdrop=chat-header] button[aria-label^=\\"Open navigation\\"]"); h.focus(); return 1')
    page.key('Enter')
    page.wait_for('!!document.querySelector("[data-snowdrop=drawer]")')
    page.key('M', ['ctrl', 'shift'])
    page.wait_for('!!document.querySelector("[data-snowdrop=member-row]")')
    quiet(page)
    page.eval('const r = document.querySelector("[data-snowdrop=member-row]"); r.setAttribute("data-journey-pick", ""); return 1')
    page.click('[data-journey-pick]')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Block")')
    click_text(page, '[role=dialog] button', 'Block')
    page.wait_for('!!document.querySelector("[data-modal-dialog][data-state=open]")')
    quiet(page)
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-modal-dialog][data-state=open]")')
    quiet(page)
    page.expect('!document.activeElement?.closest("[data-snowdrop=drawer]")', 'focus went to the navigation drawer behind the member drawer')


@journey()
def a_shortcut_pressed_with_a_dropdown_menu_open_closes_it_and_acts(page):
    """The composer's More options menu is open and Ctrl+F is pressed: the menu closes, then the search panel opens with focus in its field (a global shortcut never acts behind a menu)."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.eval('const b = document.querySelector("[data-snowdrop=composer-input]").closest("form, [data-snowdrop=composer]").querySelector("button[aria-label=\\"More options\\"]"); b.focus(); return 1')
    page.key('Enter')
    page.wait_for('!!document.querySelector("[role=menu]")')
    page.key('f', ['ctrl'])
    page.wait_for('!document.querySelector("[role=menu]") && document.activeElement?.closest("[data-snowdrop=search-panel]") !== null', 5000)
    quiet(page)
    page.expect('!document.querySelector("[role=menu]") && document.activeElement?.closest("[data-snowdrop=search-panel]") !== null', 'the search panel did not keep focus once the menu closed')


@journey()
def a_keybind_reset_or_conflict_prompt_hands_focus_to_the_recorder(page):
    """Settings > Keybinds: a shortcut changed, then its reset button (it goes once reset), and a shortcut another command has, then Cancel on the prompt (it goes): focus lands on that binding's own shortcut button, not the dialog."""
    open_settings_page(page, 'Keybinds')
    recorder = '[aria-label^=\\"Shortcut for Open settings:\\"]'
    page.eval(f'const b = document.querySelector("{recorder}"); b.scrollIntoView(); b.focus(); return 1')
    page.key('Enter')
    page.key('j', ['ctrl', 'alt'])
    page.wait_for('!!document.querySelector("[aria-label=\\"Reset Open settings to default\\"]")')
    page.eval('const b = document.querySelector("[aria-label=\\"Reset Open settings to default\\"]"); b.focus(); return 1')
    page.key('Enter')
    page.wait_for('!document.querySelector("[aria-label=\\"Reset Open settings to default\\"]")')
    quiet(page)
    page.expect(f'document.activeElement === document.querySelector("{recorder}")', 'focus did not land on the shortcut button after its reset went')
    page.key('Enter')
    page.key('k', ['ctrl'])
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Cancel")')
    focus_button(page, 'Cancel')
    page.key('Enter')
    page.wait_for('![...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Cancel")')
    quiet(page)
    page.expect(f'document.activeElement === document.querySelector("{recorder}")', 'focus did not land on the shortcut button after the prompt went')


@journey()
def a_member_menus_profile_item_moves_focus_into_the_card(page):
    """A member's context menu, Profile: the card opens with focus inside it, as it does from a click or Enter on the row (not back on the row)."""
    group_details(page, 'allotment')
    open_menu(page, '[data-snowdrop=member-row]')
    click_menu_item(page, 'Profile')
    page.wait_for('!!document.querySelector("[role=dialog][aria-label$=\\"profile\\"]")')
    quiet(page)
    page.expect('!!document.activeElement?.closest("[role=dialog][aria-label$=\\"profile\\"]")', 'focus is not in the profile card')


@journey()
def the_shortcut_recorder_refuses_a_plain_enter_key(page):
    """Settings > Keybinds: recording Enter for a command that is global is refused with a short message and changes nothing (it would stop buttons activating)."""
    open_settings_page(page, 'Keybinds')
    recorder = '[aria-label^=\\"Shortcut for Open settings:\\"]'
    page.eval(f'const b = document.querySelector("{recorder}"); b.scrollIntoView(); b.focus(); return 1')
    page.key('Enter')
    page.key('Enter')
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("Enter, Space and plain keys")')
    page.expect('!document.querySelector("[aria-label=\\"Reset Open settings to default\\"]")', 'Enter was recorded as the shortcut')


# ------------------------------------------------------------------ the forward dialog and its subjects (M5, M15)

FORWARD_DIALOG = 'document.querySelector("[role=dialog]")'


def open_forward_on_incoming(page, text):
    """A message arrives in Priya's chat and Ctrl+Shift+S opens Forward on it; returns its author, sent time and row selector."""
    open_conversation(page, 'dm-priya')
    author, sent = deliver_and_find(page, 'dm-priya', text)
    row = f'[data-message-id="{author}:{sent}"]'
    page.click(row)
    page.wait_for(f'document.activeElement === document.querySelector({row!r})')
    page.key('s', ['ctrl', 'shift'])
    page.wait_for(f'!!{FORWARD_DIALOG}')
    return author, sent, row


@journey()
def forward_closes_when_its_message_is_deleted_for_everyone(page):
    """Forward is open on a message; its sender deletes it for everyone: the dialog goes with the message (M15, a dialog whose subject disappears closes), instead of staying open to forward the deleted text."""
    author, sent, row = open_forward_on_incoming(page, 'forward then delete')
    emit(page, 'messageDeleted', {'conversationId': page.eval('__journey.conversationId("dm-priya")'), 'authorId': author, 'targetSentAt': sent})
    page.wait_for(f'document.querySelector({row!r}).textContent.includes("was deleted")')
    quiet(page)
    page.expect(f'!{FORWARD_DIALOG}', 'Forward is still open for a message that was deleted for everyone')


@journey()
def forward_does_not_send_to_a_group_left_after_it_was_picked(page):
    """A group is picked in Forward, then you leave it on the phone: the message must not be sent into the group you left (the dialog refuses to pick such a chat in the first place, M5)."""
    details = group_details(page, 'allotment')
    open_forward_on_incoming(page, 'forward into a group')
    page.type_fast('allotment')
    page.key('Enter')
    page.wait_for(f'{FORWARD_DIALOG}.textContent.includes("1 of 5 chosen")')
    update_group(page, details, [], {}, left=True)
    quiet(page)
    page.key('Enter', ['ctrl'])  # on to the editor step
    quiet(page)
    if page.eval(f'!!{FORWARD_DIALOG}'):
        page.key('Enter', ['ctrl'])  # send
    settle(page, 500)  # the send, if there is one, runs on the demo backend
    page.expect('!__journey.state().conversations.find((c) => c.key === "allotment").expectedPreview.includes("forward into a group")', 'a message was forwarded into a group you left')


@journey()
def forward_can_unpick_a_chat_that_became_unavailable(page):
    """A group is picked in Forward, then you leave it on the phone: picking it again (Enter on its row) takes it off the list, so it does not keep one of the five places or the footer's "will be skipped" line."""
    details = group_details(page, 'allotment')
    open_forward_on_incoming(page, 'forward then unpick')
    page.type_fast('allotment')
    page.key('Enter')
    page.wait_for(f'{FORWARD_DIALOG}.textContent.includes("1 of 5 chosen")')
    update_group(page, details, [], {}, left=True)
    quiet(page)
    page.key('Enter')
    quiet(page)
    page.expect(f'!{FORWARD_DIALOG}.textContent.includes("of 5 chosen")', 'a chat that became unavailable stays picked and cannot be taken off')


@journey()
def forward_search_keeps_taking_typing_after_a_chat_is_clicked(page):
    """In Forward, a chat is picked with the mouse and the user types to find the next one: the letters go to the search field, as they did before the click."""
    open_forward_on_incoming(page, 'forward click then type')
    page.click('[role=dialog] [role=option]')
    quiet(page)
    page.type('ines')
    quiet(page)
    page.expect(f'{FORWARD_DIALOG}.querySelector("input").value === "ines"', 'typing after clicking a chat did not reach the search field')


@journey()
def a_group_you_left_offers_no_sending_actions_on_a_message(page):
    """In a group you left, a message's menu keeps Copy and Delete for me but offers no sending action: no reaction, pin, reply or edit (M1)."""
    details = group_details(page, 'allotment')
    author, sent = deliver_and_find(page, 'allotment', 'read only now')
    row = f'[data-message-id="{author}:{sent}"]'
    update_group(page, details, [], {}, left=True)
    page.wait_for('!document.querySelector("[data-snowdrop=composer-input]")')
    quiet(page)
    open_menu(page, row)
    labels = 'JSON.stringify([...document.querySelectorAll("[role^=menuitem]")].map((e) => e.textContent.trim()))'
    page.expect(f'{labels}.includes("Copy text") && {labels}.includes("Delete for me")', 'the menu lost Copy text or Delete for me')
    for gone in ('Add reaction', 'Pin message', 'Reply', 'Edit message', 'Delete for everyone'):
        page.expect(f'!{labels}.includes({gone!r})', f'a group you left still offers {gone}')


@journey()
def photo_viewer_stays_open_when_the_window_narrows_below_760(page):
    """A photo is open in the viewer; the window is made narrower than 760 px (a tiled window, a drag of the edge): the viewer stays open on the same photo, as it does for every width above."""
    select_space(page, 'Work')
    open_conversation(page, 'orchard-design')
    tile = '[data-open-attachment]'
    page.wait_for(f'!!document.querySelector({tile!r})')
    page.eval(f'(document.querySelector({tile!r}).scrollIntoView({{ block: "center" }}), 1)')
    quiet(page)
    settle(page, 400)
    page.eval(f'(document.querySelector({tile!r}).focus(), 1)')
    page.key('Enter')  # from the keyboard: a click can land while the list is still settling
    page.wait_for('!!document.querySelector("[role=dialog] img")')
    page.resize(800, 800)  # above the breakpoint: nothing changes
    quiet(page)
    page.expect('!!document.querySelector("[role=dialog] img")', 'the viewer closed at 800 px')
    page.resize(630, 800)
    quiet(page)
    page.expect('!!document.querySelector("[role=dialog] img")', 'the viewer closed when the window went below 760 px')


@journey()
def a_focused_message_keeps_focus_when_the_window_narrows_below_760(page):
    """A message has focus (clicked); the window is made narrower than 760 px: the message still has focus, not the page (M15: focus is never left on the page)."""
    open_conversation(page, 'dm-priya')
    last = page.eval('(() => { const m = document.querySelectorAll("[data-snowdrop=message]"); return m[m.length - 1].getAttribute("data-message-id"); })()')
    row = f'[data-message-id="{last}"]'
    page.click(row)
    page.wait_for(f'document.activeElement === document.querySelector({row!r})')
    page.resize(630, 800)
    # The window is narrow in layout px (window px over the zoom) and the message row is on the page again: only then is the
    # focus worth checking. (A fixed quiet period was not enough when the machine was busy.)
    page.wait_for(f'innerWidth / parseFloat(getComputedStyle(document.documentElement).zoom) < 760 && !!document.querySelector({row!r})')
    quiet(page)
    page.expect(f'document.activeElement === document.querySelector({row!r})', 'focus fell to the page when the window went below 760 px')


@journey(settings=TUI_SETTINGS)
def global_search_no_results_text_stays_inside_the_dialog(page):
    """Search all chats (TUI shell), a 150-character link with no spaces typed into the field: the "No results for" line shows it inside the dialog, not running past its edge."""
    page.key('F', ['ctrl', 'shift'])
    page.wait_for('!!document.querySelector("[role=dialog] input")')
    page.eval(
        'const i = document.querySelector("[role=dialog] input"); const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;'
        ' set.call(i, "https://example.test/" + "a".repeat(130)); i.dispatchEvent(new Event("input", { bubbles: true })); return 1'
    )
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("No results for")')
    quiet(page)
    page.expect('(() => { const d = document.querySelector("[role=dialog]"); const r = d.getBoundingClientRect().right; return [...d.querySelectorAll("p")].every((e) => e.getBoundingClientRect().right <= r + 1); })()', 'the query text runs out of the search dialog')


@journey()
def typing_in_the_settings_search_of_a_narrow_window_keeps_the_field(page):
    """Settings in a 700 px window, a word typed in the search field: the field stays on screen with focus and holds the whole word, the results below it (M15)."""
    page.resize(630, 800)
    settle(page, 300)
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type('theme')
    settle(page, 400)
    page.expect('document.activeElement === document.querySelector("input[type=search]")', 'focus fell to the page when the results replaced the nav')
    page.expect('document.querySelector("input[type=search]")?.value === "theme"', 'the narrow search kept the whole query')
    page.expect('(() => { const r = document.querySelector("input[type=search]").getBoundingClientRect(); return r.width > 0 && r.bottom > 0 && r.top < innerHeight; })()', 'the search field left the screen')
    page.expect('[...document.querySelectorAll("[role=status]")].some((e) => e.textContent.includes("Results for"))', 'no results showed under the field')


@journey()
def esc_in_the_settings_search_clears_the_field_first(page):
    """Settings, a word typed in the search field: the first Esc clears the field and Settings stays open (SearchInput: Escape clears first, then bubbles); the second closes it."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast('theme')
    page.wait_for('document.querySelector("input[type=search]").value === "theme"')
    page.key('Escape')
    settle(page, 300)
    page.expect('!!document.querySelector("[role=dialog]")', 'Esc closed Settings instead of clearing the search')
    page.expect('document.querySelector("input[type=search]").value === ""', 'Esc did not clear the search')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')


@journey()
def closing_settings_in_a_narrow_window_with_no_chat_open_keeps_focus_off_the_page(page):
    """Settings opened over a 700 px window with no chat open, closed with Esc: focus goes to the header's menu button that opens the navigation, not the page (M15)."""
    page.resize(630, 800)
    settle(page, 300)
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for('document.activeElement !== document.body')
    page.expect('document.activeElement === document.querySelector("[data-snowdrop=chat-header] button[aria-label^=\\"Open navigation\\"]")', 'focus did not go to the header menu button')


@journey()
def chat_blocked_on_the_phone_under_an_open_sticker_picker(page):
    """The sticker picker is open (focus on a sticker); the phone blocks that chat: the picker goes with the composer and focus is not left on the page (M15, like the focused composer)."""
    open_conversation(page, 'dm-priya')
    page.eval('(document.querySelector("[data-snowdrop=composer] button[aria-label=\\"Stickers\\"]").click(), 1)')
    page.wait_for('document.activeElement?.matches("[data-snowdrop=sticker-cell]")')
    block_on_the_phone(page, 'dm-priya')
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the sticker picker went with the composer')


@journey()
def closing_the_mini_player_keeps_focus_off_the_page(page):
    """A voice note is playing; Tab-reaching the mini player's Close and pressing Enter removes the player: focus goes on to something that stays, never the page (M15)."""
    open_conversation(page, 'dm-priya')
    deliver_voice_note(page, 'dm-priya')
    page.eval('(document.querySelector("[data-voice-toggle]").click(), 1)')
    page.wait_for('!!document.querySelector("[aria-label=\\"Voice message playing\\"]")')
    page.eval('(document.querySelector("[aria-label=\\"Close voice message player\\"]").focus(), 1)')
    page.key('Enter')
    page.wait_for('!document.querySelector("[aria-label=\\"Voice message playing\\"]")')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the mini player closed')


@journey()
def adding_a_received_emoji_keeps_focus_off_the_page(page):
    """P14, M15: Enter on a received emoji's "Add to my emoji" adds it; the card shows "Added" and focus stays on something in it (or the emoji it came from), never the page."""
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
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page after Add to my emoji')


# ------------------------------------------------------------------ profiles and members

MEMBER_ROW = '[data-snowdrop=members] [data-snowdrop=member-row]'
PROFILE_CARD = '[role=dialog][aria-label$="profile"]'


def make_me_admin_of(page, details):
    """The phone makes the user the group's only admin; waits for the member list to show its Admins section."""
    update_group(page, details, [details[3]], {})
    page.wait_for('!!document.querySelector("[data-snowdrop=members] section[aria-label=Admins]")')
    quiet(page)


def open_member_card(page, member):
    """Focuses a member's row and presses Enter: their profile card opens."""
    page.eval(f'(document.querySelector(\'{MEMBER_ROW}[data-member-id="{member}"]\').focus(), 1)')
    page.key('Enter')
    page.wait_for(f'!!document.querySelector({PROFILE_CARD!r})')
    quiet(page)


@journey()
def profile_card_stays_open_when_its_member_is_made_admin(page):
    """A member's profile card is open from the member list and the phone makes that member an admin: the card stays (it only gains the "Group admin" badge), as it does when the member is renamed; it must not close under the reader."""
    details = group_details(page, 'allotment')
    make_me_admin_of(page, details)
    target = next(m for m in details[2] if m != details[3])
    open_member_card(page, target)
    update_group(page, details, [details[3], target], {})
    page.wait_for(f'!!document.querySelector("[data-snowdrop=members] section[aria-label=Admins] [data-member-id=\\"{target}\\"]")')
    quiet(page)
    page.expect(f'!!document.querySelector({PROFILE_CARD!r})', 'the profile card closed when its member was made an admin')


@journey()
def request_answered_on_the_phone_under_a_focused_approve_button(page):
    """An admin has a join request's Approve button focused in the member list and the phone answers that request: the row goes and focus goes to the next row's button (else the list), never the page (M15, a focused row that disappears)."""
    details = group_details(page, 'allotment')
    make_me_admin_of(page, details)
    ines = page.eval('__journey.conversationId("dm-ines")').split(':', 1)[1]
    mum = page.eval('__journey.conversationId("dm-mum")').split(':', 1)[1]
    update_group(page, details, [details[3]], {}, requestingMemberIds=[ines, mum])
    page.wait_for('document.querySelectorAll("[data-snowdrop=pending-row]").length === 2')
    quiet(page)
    page.eval('const b = document.querySelector("[data-snowdrop=pending-row] button"); b.focus(); return 1')
    update_group(page, details, [details[3]], {}, requestingMemberIds=[mum])
    page.wait_for('document.querySelectorAll("[data-snowdrop=pending-row]").length === 1')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the request that had focus was answered on the phone')


@journey()
def contact_added_on_the_phone_under_a_focused_add_members_checkbox(page):
    """Add members is open with a contact's checkbox focused and that contact is added to the group on the phone: their row turns "In this group" (disabled), and focus is not left on the page (M15)."""
    details = group_details(page, 'allotment')
    ines = page.eval('__journey.conversationId("dm-ines")').split(':', 1)[1]
    click_text(page, '[data-snowdrop=members] button', 'Add members')
    page.wait_for('!!document.querySelector("[role=dialog] input[aria-label=\\"Search contacts to add\\"]")')
    page.click('[role=dialog] input[aria-label="Search contacts to add"]')
    page.type_fast('Ines')
    quiet(page)
    page.eval('const l = [...document.querySelectorAll("[role=dialog] li")].find((e) => /Ines/.test(e.textContent)); const i = l.querySelector("input"); i.focus(); return 1')
    page.expect('document.activeElement?.type === "checkbox"', 'the probe did not focus the checkbox')
    update_group(page, (details[0], details[1], details[2] + [ines], details[3]), [], {})
    page.wait_for('/In this group/.test([...document.querySelectorAll("[role=dialog] li")].find((e) => /Ines/.test(e.textContent)).textContent)')
    quiet(page)
    page.expect(FOCUS_ON_PAGE, 'focus fell to the page when the focused contact joined the group meanwhile')


@journey()
def make_admin_question_closes_when_its_member_leaves_the_group(page):
    """The Make admin question is open for a member and that member is removed from the group (by another admin): the question closes with a short toast, as any dialog whose subject disappeared (M15), instead of staying open to ask about someone who is not there."""
    details = group_details(page, 'allotment')
    make_me_admin_of(page, details)
    target = next(m for m in details[2] if m != details[3])
    open_menu(page, f'{MEMBER_ROW}[data-member-id="{target}"]')
    click_menu_item(page, 'Make admin')
    page.wait_for('!!document.querySelector("[data-modal-dialog][data-state=open]")')
    quiet(page)
    update_group(page, (details[0], details[1], [m for m in details[2] if m != target], details[3]), [details[3]], {})
    page.wait_for(f'!document.querySelector("{MEMBER_ROW}[data-member-id=\\"{target}\\"]")')
    quiet(page)
    page.expect('!document.querySelector("[data-modal-dialog][data-state=open]")', 'the dialog stayed open for a member who is no longer in the group')


@journey()
def a_long_unbroken_profile_name_stays_inside_the_card(page):
    """A member whose profile name is 26 wide capitals without a space (the longest Signal allows) and who is saved under another name: the card shows the whole profile name, wrapped, not cut off at the card's edge."""
    details = group_details(page, 'allotment')
    target = next(m for m in details[2] if m != details[3])
    emit(page, 'contactUpdated', {'id': target, 'name': 'Nickname', 'profileName': 'W' * 26, 'color': '#336699'})
    quiet(page)
    open_member_card(page, target)
    page.expect(f'(() => {{ const c = document.querySelector({PROFILE_CARD!r}); const p = c.querySelector("[class*=_profileName_]"); return p.getBoundingClientRect().right <= c.firstElementChild.getBoundingClientRect().right + 1; }})()', 'a profile name of 26 wide letters runs out of the card')


@journey()
def my_profile_follows_a_name_changed_on_the_phone(page):
    """Settings > My profile is open with nothing edited and the phone changes the user's name: the fields show the new name, and Save stays off (nothing was edited here), so Save cannot write the old name back over the phone's."""
    me = page.eval('__journey.state().selfId')
    open_settings_page(page, 'My profile')
    emit(page, 'contactUpdated', {'id': me, 'name': 'Phone Renamed', 'profileName': 'Phone Renamed', 'profileGivenName': 'Phone', 'profileFamilyName': 'Renamed', 'color': '#336699', 'isSelf': True})
    quiet(page)
    settle(page, 300)
    page.expect('[...document.querySelectorAll("[role=dialog] input")].some((i) => i.value === "Phone")', 'My profile still shows the old name after the phone changed it')


@journey()
def leave_group_asks_in_an_alertdialog(page):
    """Leave group asks about something destructive: the question is an alertdialog (a screen reader reads it out at once), and Cancel has focus."""
    group_details(page, 'allotment')
    open_group_dialog(page, 'Leave group', 'You will no longer be able to send')
    page.expect('!!document.querySelector("[role=alertdialog]")', 'the confirmation is not an alertdialog')
    page.expect('document.activeElement.textContent.trim() === "Cancel"', 'focus is not on Cancel')


@journey()
def resetting_vim_settings_does_not_bring_the_intro_toast_back(page):
    """Vim mode turned on from Settings > Plugins shows its intro toast once (M10); Reset to defaults in its settings, then off and on again, must not show it a second time."""
    page.eval('const mo = new MutationObserver((ms) => { for (const m of ms) for (const n of m.addedNodes) if ((n.textContent || "").includes("Vim mode on")) window.__intro = (window.__intro || 0) + 1; }); mo.observe(document.body, {subtree: true, childList: true}); window.__intro = 0; return 1')
    open_settings_page(page, 'Plugins')
    page.click('[aria-label="Enable Vim Mode"]')
    page.wait_for(f'{INTRO_COUNT} === 1')
    page.click('[aria-label="Vim Mode settings"]')
    quiet(page)
    # A visible setting changed, so Reset to defaults has something to reset (it is inert otherwise).
    page.eval('const d = [...document.querySelectorAll("[data-modal-dialog][data-state=open]")].pop(); d.querySelector("input, [role=switch]").click(); return 1')
    page.wait_for('[...document.querySelectorAll("button")].some((b) => b.textContent.trim() === "Reset to defaults" && !b.disabled)')
    click_text(page, 'button', 'Reset to defaults')
    page.wait_for('!!document.querySelector("[role=alertdialog]")')
    click_text(page, '[role=alertdialog] button', 'Reset')
    page.wait_for('!document.querySelector("[role=alertdialog]")')
    quiet(page)
    click_text(page, 'button', 'Done')
    quiet(page)
    page.click('[aria-label="Disable Vim Mode"]')
    quiet(page)
    page.click('[aria-label="Enable Vim Mode"]')
    settle(page, 1500)
    page.expect(f'{INTRO_COUNT} === 1', 'the intro toast showed again after Reset to defaults')


# ------------------------------------------------------------------ a save that fails with the connection down (M15)

IN_THE_DIALOG = 'document.querySelector("[role=dialog]").contains(document.activeElement)'


@journey()
def new_group_failing_to_create_keeps_focus_in_the_dialog(page):
    """New group, named, with the connection down: Enter fails inline ("Check your connection"), and focus stays in the dialog so Enter can try again, not on the page behind it (M15)."""
    page.key('k', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    page.type_fast('>new message')
    page.key('Enter')
    page.wait_for('[...document.querySelectorAll("[role=dialog] [role=option], [role=dialog] [cmdk-item]")].some((e) => e.textContent.trim() === "New group")', 5000)
    click_text(page, '[role=dialog] [role=option], [role=dialog] [cmdk-item]', 'New group')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Next without members")')
    click_text(page, '[role=dialog] button', 'Next without members')
    page.wait_for('document.activeElement?.matches("[role=dialog] input")')
    page.type_fast('Offline crew')
    drop_connection(page)
    page.key('Enter')
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("Check your connection")')
    quiet(page)
    forget_expected_errors(page)
    page.expect(IN_THE_DIALOG, 'focus fell to the page when creating the group failed')


@journey()
def edit_group_failing_to_save_keeps_focus_in_the_dialog(page):
    """Edit group, the name changed, with the connection down: Enter fails inline, and focus stays in the dialog, not on the page behind it (M15)."""
    open_conversation(page, 'allotment')
    page.click('[data-snowdrop=chat-header] h1 button')
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Edit group')
    page.wait_for('[...document.querySelectorAll("[role=dialog]")].some((d) => d.textContent.includes("Group name"))')
    quiet(page)
    page.type_fast(' more')
    drop_connection(page)
    page.key('Enter')
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("Check your connection")')
    quiet(page)
    forget_expected_errors(page)
    page.expect(IN_THE_DIALOG, 'focus fell to the page when saving the group failed')


@journey()
def my_profile_failing_to_save_keeps_focus_in_settings(page):
    """Settings > My profile, a name typed, with the connection down: Enter fails inline, and focus stays in Settings, not on the page behind it (M15)."""
    open_settings_page(page, 'My profile')
    page.eval('const i = document.querySelector("[role=dialog] input[aria-required=true]"); i.focus(); return 1')
    page.type_fast('x')
    drop_connection(page)
    page.key('Enter')
    page.wait_for('document.querySelector("[role=dialog]").textContent.includes("Check your connection")')
    quiet(page)
    forget_expected_errors(page)
    page.expect(IN_THE_DIALOG, 'focus fell to the page when saving the profile failed')


STORED_BEHAVIOUR = 'JSON.parse(localStorage.getItem("snowdrop.settings")).data.behaviour'


@journey(
    settings={'behaviour': {'sendTypingIndicators': False, 'sendReadReceipts': False}},
)
def reset_all_settings_keeps_the_privacy_switches_the_user_turned_off(page):
    """Data & storage > Reset all settings says theme, keybinds, plugins and Custom CSS go back to their defaults. The two
    switches the user turned off so that nothing is sent about them (typing indicators, read receipts) are not among
    them, and must still be off after the reset."""
    open_settings_page(page, 'Data & storage')
    page.eval('const b = [...document.querySelectorAll("button")].find((e) => e.textContent.trim() === "Reset…"); b.scrollIntoView(); window.__beforeReset = 1; return 1')
    quiet(page)
    click_text(page, 'button', 'Reset…')
    page.wait_for('/Reset all settings\\?/.test(document.body.textContent)')
    click_text(page, '[role=dialog] button', 'Reset settings')
    page.wait_for('window.__beforeReset === undefined && !!window.__journey && !!document.querySelector("[data-snowdrop=conversation-row]")', 20000)
    page.expect(f'{STORED_BEHAVIOUR}.sendTypingIndicators === false && {STORED_BEHAVIOUR}.sendReadReceipts === false', 'Reset all settings switched typing indicators or read receipts back on')


@journey()
def a_click_waits_for_a_popup_to_take_its_place(page):
    """The harness: a popup sits above the window until its place is known (as Radix's do). A click on something in it
    waits for that, rather than land where nothing is."""
    page.eval(
        'const b = document.createElement("button"); b.id = "late"; b.textContent = "late";'
        ' b.style.cssText = "position:fixed;left:300px;top:200px;width:80px;height:40px;z-index:99999;transform:translate(0,-900%)";'
        ' b.onclick = () => { window.__late = true; }; document.body.append(b);'
        ' setTimeout(() => { b.style.transform = "none"; }, 400); return 1;'
    )
    page.click('#late')
    page.expect('window.__late === true', 'the click missed the popup')


# Another program that selects text: it owns the screen's one selection for half a second.
SELECT_ELSEWHERE = (
    'import gi; gi.require_version("Gtk", "3.0"); gi.require_version("Gdk", "3.0"); from gi.repository import Gdk, GLib, Gtk;'
    ' Gtk.Clipboard.get(Gdk.SELECTION_PRIMARY).set_text("selected elsewhere", -1);'
    ' print("selected", flush=True); GLib.timeout_add(500, Gtk.main_quit); Gtk.main()'
)


@journey()
def text_selected_in_another_program_leaves_the_pages_selection(page):
    """The harness: the journeys run at once share a screen, and X has one selection for all of it. Text selected in another
    of them must not collapse this page's selection (WebKit does that when it loses the screen's)."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('all of this')
    page.key('a', ['ctrl'])
    selected = f'(() => {{ const e = document.querySelector({COMPOSER!r}); return e.selectionStart === 0 && e.selectionEnd === 11; }})()'
    page.wait_for(selected)
    settle(page, 200)  # until WebKit has told the screen about it
    other = subprocess.Popen([sys.executable, '-c', SELECT_ELSEWHERE], stdout=subprocess.PIPE, text=True)
    if other.stdout.readline().strip() != 'selected':
        raise AssertionError('the other program did not select anything')
    page.expect_stays(selected, 400)
    other.wait(5)


DETAILS_ITEM = '[...document.querySelectorAll("[role=menu] [role=menuitem]")].find((i) => i.textContent.includes("Message details"))'
LEFT, RIGHT = 1, 3
PRESS, RELEASE = Gdk.EventType.BUTTON_PRESS, Gdk.EventType.BUTTON_RELEASE


def right_press_a_message(page):
    """Right button down on the newest message, its menu open; returns where "Message details" is."""
    open_conversation(page, 'dm-priya')
    send(page, 'details of this one')
    x, y = page._centre('[data-message-id]:is([data-current])')
    page._move_to(x, y)
    page._pointer_event(PRESS, x, y, button=RIGHT)
    page.wait_for('!!document.querySelector("[role=menu]")')
    at = page.eval(f'(() => {{ const r = ({DETAILS_ITEM}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }})()')
    page._move_to(*at)
    return at


def left_click_at(page, at):
    page._pointer_event(PRESS, *at, button=LEFT)
    pump(40)
    page._pointer_event(RELEASE, *at, button=LEFT, state=Gdk.ModifierType.BUTTON1_MASK)


@journey(motion=True)
def a_right_click_let_go_on_the_menu_then_a_left_click_keeps_the_dialog(page):
    """A quick hand: right button down on a message, let go over "Message details" (which picks it), then the left click meant for the item. The dialog stays; a click outside it later closes it."""
    at = right_press_a_message(page)
    page._pointer_event(RELEASE, *at, button=RIGHT, state=Gdk.ModifierType.BUTTON3_MASK)
    page.wait_for('!!document.querySelector("[role=dialog]")')
    left_click_at(page, at)
    page.expect_stays('!!document.querySelector("[role=dialog]")', 700)
    left_click_at(page, at)
    page.wait_for('!document.querySelector("[role=dialog]")')


@journey(motion=True)
def a_double_click_on_a_menu_item_keeps_its_dialog(page):
    """A double-click on "Message details": the second click lands outside the dialog the first one opened, and does not close it."""
    at = right_press_a_message(page)
    page._pointer_event(RELEASE, 5, 5, button=RIGHT, state=Gdk.ModifierType.BUTTON3_MASK)
    left_click_at(page, at)
    page.wait_for('!!document.querySelector("[role=dialog]")')
    left_click_at(page, at)
    page.expect_stays('!!document.querySelector("[role=dialog]")', 700)


@journey()
def a_dialog_stays_when_its_message_scrolls_out_of_view(page):
    """Message details is open and the list moves far enough to drop the message's row: the dialog stays, and closing it leaves focus in the chat, not on the page."""
    open_conversation(page, 'dm-priya')
    fill(page, count=90)
    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    row = page.eval('document.activeElement.getAttribute("data-message-id")')
    gone = f'[data-message-id="{row}"]'
    open_details_of_current(page)
    page.eval(f'return (document.querySelector({SCROLLER!r}).scrollTop = 0, 1)')
    page.wait_for(f'!document.querySelector({gone!r})')
    page.expect_stays('!!document.querySelector("[role=dialog]")', 500)
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.wait_for('document.activeElement !== document.body')
