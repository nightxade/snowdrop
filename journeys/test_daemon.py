"""
The daemon tier: the web build (`connection.backend = 'signal-cli'`) against the real snowdrop-daemon over HTTP,
with the daemon talking to a fake Signal and the journey driving the cast (journeys/daemon_world.py). Run with
`journeys/run.py --backend daemon` (or `npm run journeys -- --backend daemon`); never part of the default tier.

Over HTTP neither signal-cli nor the daemon sends `receiveCatchingUp` / `receiveCaughtUp` (daemon D31), so the web
build never holds its sidebar for a catch-up: what arrives shows as it arrives. The last journey pins that.
"""
from common import COMPOSER, MESSAGE, PREVIEW, send
from daemon_steps import (
    PREVIEW_TEXTS, ROW, ROW_LABELS, TYPING_LINE, chat_shows, contact_has_received, message_with, open_chat, our_status, row_of, until, wait_for_row,
)
from daemon_world import ARRIVAL_MS
from harness import journey


@journey(backend='daemon')
def a_contacts_message_arrives_in_the_sidebar_and_the_chat(page, world):
    """A contact writes: the chat appears in the sidebar with the message as its preview, and the message is in the chat when it is opened."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hello from ada')
    wait_for_row(page, ada)
    page.wait_for(f'[...document.querySelectorAll({PREVIEW!r})].some((p) => p.textContent.includes("hello from ada"))', ARRIVAL_MS)
    open_chat(page, ada)
    page.wait_for(chat_shows('hello from ada'))


@journey(backend='daemon')
def a_group_message_arrives_under_the_groups_name_and_our_reply_reaches_the_members(page, world):
    """A member writes to a group we are in: the chat appears in the sidebar under the group's name, with their message. We answer in it, and every member's inbox at the fake Signal has the reply."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    club = world.group('Book club', ada, [bo])
    page.open()
    club.says(ada, 'welcome to the club')
    page.wait_for(f'[...document.querySelectorAll({ROW!r})].some((b) => (b.getAttribute("aria-label") || "").includes("Book club"))', ARRIVAL_MS)
    page.eval(
        'for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' ([...document.querySelectorAll({ROW!r})].find((b) => (b.getAttribute("aria-label") || "").includes("Book club"))).setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click('[data-journey-pick]')
    page.wait_for(f'!!document.querySelector({COMPOSER!r})')
    page.wait_for(chat_shows('welcome to the club'))
    send(page, 'glad to be here')
    until(page, contact_has_received(ada, 'glad to be here'), 'the creator to receive the reply')
    until(page, contact_has_received(bo, 'glad to be here'), 'the other member to receive the reply')
    page.expect(chat_shows('glad to be here'))


@journey(backend='daemon')
def a_strangers_message_is_a_message_request(page, world):
    """Someone we have not accepted writes: the chat is a message request, and its preview does not show what they wrote."""
    stranger = world.contact('Stranger', accepted=False)
    page.open()
    stranger.says('buy my thing')
    wait_for_row(page, stranger)
    page.wait_for(f'{row_of(stranger)}.getAttribute("aria-label").includes("message request")', ARRIVAL_MS)
    page.expect(f'![...document.querySelectorAll({PREVIEW!r})].some((p) => p.textContent.includes("buy my thing"))')


@journey(backend='daemon')
def we_reply_and_the_contact_receives_it(page, world):
    """We answer in the chat: the message shows as sent, and the contact's inbox at the fake Signal has it."""
    ada = world.contact('Ada')
    page.open()
    ada.says('are you there')
    open_chat(page, ada)
    page.wait_for(chat_shows('are you there'))
    send(page, 'yes, here')
    until(page, contact_has_received(ada, 'yes, here'), 'the contact to receive the reply')
    page.expect(chat_shows('yes, here'))


@journey(backend='daemon')
def delivery_and_read_receipts_show_on_our_message(page, world):
    """The contact's delivery receipt and then their read receipt change the mark on our message: sent, delivered, read."""
    ada = world.contact('Ada')
    page.open()
    ada.says('hi')
    open_chat(page, ada)
    page.wait_for(chat_shows('hi'))
    send(page, 'did you get this')
    until(page, contact_has_received(ada, 'did you get this'), 'the contact to receive the message')
    page.wait_for(f'{our_status(page, "did you get this")} === "sent"', ARRIVAL_MS)
    ada.delivered()
    page.wait_for(f'{our_status(page, "did you get this")} === "delivered"', ARRIVAL_MS)
    ada.reads()
    page.wait_for(f'{our_status(page, "did you get this")} === "read"', ARRIVAL_MS)


@journey(backend='daemon')
def reactions_to_their_message_and_to_ours_show(page, world):
    """The contact reacts to one of their own messages and to one of ours: each reaction shows on its message."""
    ada = world.contact('Ada')
    page.open()
    theirs = ada.says('react to this')
    open_chat(page, ada)
    page.wait_for(chat_shows('react to this'))
    ada.reacts('👍', theirs, author=ada.aci)
    page.wait_for(f'!!({message_with("react to this")}).querySelector("[data-reaction=\\"👍\\"]")', ARRIVAL_MS)
    send(page, 'and to this')
    until(page, contact_has_received(ada, 'and to this'), 'the contact to receive the message')
    ours = [m for m in ada._received if m.get('text') == 'and to this'][0]
    ada.reacts('❤️', ours)
    page.wait_for(f'!!({message_with("and to this")}).querySelector("[data-reaction=\\"❤️\\"]")', ARRIVAL_MS)


@journey(backend='daemon')
def a_typing_indicator_shows_and_goes(page, world):
    """The contact starts typing in the open chat: the line under the composer says so, and it clears when they stop."""
    ada = world.contact('Ada')
    page.open()
    ada.says('one moment')
    open_chat(page, ada)
    page.wait_for(chat_shows('one moment'))
    page.expect(f'document.querySelector({TYPING_LINE!r}).textContent.trim() === ""')
    ada.types()
    page.wait_for(f'document.querySelector({TYPING_LINE!r}).textContent.trim() !== ""', ARRIVAL_MS)
    ada.stops_typing()
    page.wait_for(f'document.querySelector({TYPING_LINE!r}).textContent.trim() === ""', ARRIVAL_MS)


@journey(backend='daemon')
def a_dropped_connection_then_a_new_message_arrives_once(page, world):
    """The server drops the daemon's connection: the daemon reconnects by itself, and a message sent after it shows exactly once."""
    ada = world.contact('Ada')
    page.open()
    ada.says('before the drop')
    open_chat(page, ada)
    page.wait_for(chat_shows('before the drop'))
    # The app sends its read receipt for the open chat a moment after showing it. A send in the first ~0.4 s after a
    # drop fails at the daemon (NETWORK_FAILURE, not retried), so let that one go first and test the message, not that.
    until(page, lambda: bool(ada.receipts()), 'the read receipt')
    before = world.state()['connections']
    world.drop_connections()
    until(page, lambda: world.state()['connections'] > before, 'the daemon to reconnect')
    ada.says('after the drop')
    page.wait_for(chat_shows('after the drop'), ARRIVAL_MS)
    page.eval('new Promise((r) => setTimeout(r, 1500))')  # a duplicate would be a late second delivery
    page.expect(chat_shows('after the drop'), 'the message shows once')
    page.expect(chat_shows('before the drop'), 'the earlier message shows once')


@journey(backend='daemon')
def messages_queued_before_the_page_connects_show_in_order(page, world):
    """Messages from two people wait at the server before the page opens. The web build gets no catching-up signal over HTTP (daemon D31), but its own rule (a quiet period) still holds the sidebar: previews read Loading… while the backlog arrives, then show each chat's newest message, newest chat first, both unread. The chat holds the three messages once, in the order sent."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    for text in ('first of three', 'second of three', 'third of three'):
        ada.says(text)
    bo.says('hello from bo')
    page.open()
    # What the sidebar's previews showed, from now on.
    page.eval(
        f'const note = () => document.querySelectorAll({PREVIEW!r}).forEach((p) => window.__previews.add(p.textContent)); window.__previews = new Set();'
        ' note(); new MutationObserver(note).observe(document.body, { childList: true, subtree: true, characterData: true }); return 1;'
    )
    page.wait_for(f'{PREVIEW_TEXTS}.length === 2 && {PREVIEW_TEXTS}.every((t) => t !== "Loading…")', ARRIVAL_MS)
    page.expect('[...window.__previews].some((t) => t === "Loading…")', 'the sidebar did not hold on Loading… while the backlog arrived')
    page.expect(f'{PREVIEW_TEXTS}.join("|") === "hello from bo|third of three"', 'the sidebar does not list the newest chat first with its newest message')
    page.expect(f'{ROW_LABELS}.every((l) => l.includes("unread"))', 'a chat with queued messages is not unread')
    open_chat(page, ada)
    page.wait_for(chat_shows('third of three'), ARRIVAL_MS)
    page.expect(
        '(() => { const t = [...document.querySelectorAll(' + repr(MESSAGE) + ')].map((m) => m.textContent);'
        ' const at = (s) => t.findIndex((x) => x.includes(s));'
        ' return at("first of three") >= 0 && at("first of three") < at("second of three") && at("second of three") < at("third of three"); })()',
        'the queued messages are not in the order they were sent',
    )
    page.expect(f'[...document.querySelectorAll({MESSAGE!r})].length === 3', 'one of the queued messages shows twice or not at all')
