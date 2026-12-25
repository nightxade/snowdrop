"""
The daemon tier, a long session: an evening in several chats without a break, with a dropped connection, a restarted daemon
and a reloaded page on the way. The other journeys test one thing each; this one is about what they leave behind.
"""
from common import COMPOSER, DISTANCE, MESSAGE, SCROLLER
from daemon_steps import CONNECTION_BANNER, PREVIEW_TEXTS, ROW_LABELS, chat_shows, message_with, open_chat, open_group, until
from daemon_world import ARRIVAL_MS
from harness import journey

ROUNDS = 12
LISTED = f'[...document.querySelectorAll({MESSAGE!r})].map((m) => (m.textContent.match(/(?:from|to) \\w+ \\d+ of evening/) || [""])[0]).filter(Boolean)'


def write(page, text):
    page.click(COMPOSER)
    page.type_fast(text)
    page.key('Enter')
    page.wait_for(f'({message_with(text)})?.hasAttribute("data-pending") === false', ARRIVAL_MS)


@journey(backend='daemon')
def an_evening_in_three_chats_loses_and_repeats_nothing(page, world):
    """Twelve rounds in two chats and a group: people write in all three while we answer in one, and in between the connection drops, the daemon restarts and the page is reloaded. In the end each chat holds what was said, once and in order, each person has each of our messages once, and nothing is unread."""
    ada = world.contact('Ada')
    bo = world.contact('Bo')
    club = world.group('Book club', ada, [bo])
    chats = {'ada': lambda: open_chat(page, ada), 'bo': lambda: open_chat(page, bo), 'club': lambda: open_group(page, 'Book club')}
    said = {name: [] for name in chats}
    page.open()
    for n in range(ROUNDS):
        here = list(chats)[n % 3]
        for name, say in (('ada', ada.says), ('bo', bo.says), ('club', lambda text: club.says(ada, text))):
            text = f'from {name} {n} of evening'
            say(text)
            said[name].append(text)
        # A chat moves up when something arrives: click once the list has settled, as a person does.
        for name in chats:
            page.wait_for(f'{PREVIEW_TEXTS}.some((t) => t.includes({said[name][-1]!r}))', ARRIVAL_MS)
        chats[here]()
        page.wait_for(chat_shows(f'from {here} {n} of evening'), ARRIVAL_MS)
        ours = f'to {here} {n} of evening'
        write(page, ours)
        said[here].append(ours)
        if n == 3:
            before = world.state()['connections']
            world.drop_connections()
            until(page, lambda: world.state()['connections'] > before, 'the daemon to connect again')
        if n == 6:
            world.stop_daemon()
            page.wait_for(f'!!document.querySelector({CONNECTION_BANNER!r})', ARRIVAL_MS)
            for name, say in (('ada', ada.says), ('bo', bo.says)):
                text = f'from {name} {100 + n} of evening'
                say(text)
                said[name].append(text)
            world.start_daemon()
            page.wait_for(f'!document.querySelector({CONNECTION_BANNER!r})', 30000)
            page.eval('(window.__errors.length = 0, 1)')  # the outage itself
        if n == 9:
            page.open()

    for name, go in chats.items():
        go()
        page.wait_for(chat_shows(said[name][-1]), ARRIVAL_MS)
        page.wait_for(f'{DISTANCE} < 3')
        # Read upwards from the end: a page of rows at a time, as only what is near the view is drawn.
        seen = page.eval(LISTED)
        for _ in range(20):
            if said[name][0] in seen:
                break
            page.scroll(SCROLLER, -300)
            page.eval('new Promise((r) => setTimeout(r, 120))')
            rows = page.eval(LISTED)
            assert len(rows) == len(set(rows)), f'a message of {name} shows twice: {rows}'
            seen = rows[: next((i for i, row in enumerate(rows) if row == seen[0]), len(rows))] + seen
        assert seen == said[name], f'the chat {name} shows {seen}, and what was said is {said[name]}'

    mine = {name: [text for text in texts if text.startswith('to ')] for name, texts in said.items()}
    until(page, lambda: len(ada.texts()) >= len(mine['ada'] + mine['club']) and len(bo.texts()) >= len(mine['bo'] + mine['club']), 'both to have our messages')
    assert sorted(ada.texts()) == sorted(mine['ada'] + mine['club']), ada.texts()
    assert sorted(bo.texts()) == sorted(mine['bo'] + mine['club']), bo.texts()
    page.wait_for(f'{ROW_LABELS}.every((label) => !label.includes("unread"))', ARRIVAL_MS)
