"""The one message layout (DECISIONS H18): a name-and-time header where the sender changes, the messages underneath at one fixed indent, profile pictures off unless asked for. Measured in real WebKitGTK."""
from pathlib import Path

from common import open_conversation, quiet
from harness import journey

SHOTS = Path(__file__).parent / 'shots'
PICTURES = {'appearance': {'showAvatars': True}}
# A settings file from before density was removed still opens (the key is ignored).
OLD_DENSITY = {'appearance': {'density': 'compact'}}

PROFILE_BUTTON = '[data-snowdrop=message] button[aria-label$="s profile"]'

# The rows of the open chat: how many, how many have a header, how many senders, and how many left edges the message text has.
SURVEY = """(() => {
  const rows = [...document.querySelectorAll('[data-snowdrop=message]')];
  const body = (r) => r.querySelector('[data-snowdrop=message-body]');
  const lefts = new Set(rows.map(body).filter(Boolean).map((b) => Math.round(b.getBoundingClientRect().left)));
  const headers = rows.filter((r) => r.querySelector('[data-snowdrop=message-author]'));
  const names = new Set(headers.map((r) => r.querySelector('[data-snowdrop=message-author]').textContent));
  return { rows: rows.length, headers: headers.length, names: names.size, lefts: [...lefts], continuations: rows.length - headers.length };
})()"""


def look_at_the_chat(page):
    """Opens a group with several senders and checks it is grouped: headers only where the sender changes, one left edge for all text."""
    open_conversation(page, 'allotment')
    quiet(page)
    survey = page.eval(SURVEY)
    assert survey['rows'] >= 6, f'too few rows to say anything: {survey}'
    assert survey['names'] >= 2, f'only one sender is visible: {survey}'
    assert survey['continuations'] >= 1, f'nothing is grouped under a header: {survey}'
    assert len(survey['lefts']) == 1, f'message text starts at {survey["lefts"]}, not at one x: {survey}'
    return survey


MEASURE = """(() => {
  const med = (xs) => { const s = [...xs].sort((a, b) => a - b); return s[Math.floor(s.length / 2)]; };
  const items = [...document.querySelectorAll('[data-snowdrop=message]')].map((r) => r.parentElement);
  const one = (it) => !it.querySelector('img, video, [data-snowdrop=poll], [role=group][aria-label=Reactions] button, [data-snowdrop=message-quote]');
  const cont = items.filter((it) => !it.hasAttribute('data-group-start') && one(it)).map((it) => it.getBoundingClientRect().height);
  const head = items.filter((it) => it.hasAttribute('data-group-start') && one(it)).map((it) => it.getBoundingClientRect().height);
  return { cont: med(cont), head: med(head), nc: cont.length, nh: head.length };
})()"""


@journey()
def a_continuation_row_is_about_the_list_height_estimate(page):
    """The list seeds unmeasured rows with one estimated height; it is the measured height of a one-line continuation row of this layout (a chat with a long run from one sender)."""
    open_conversation(page, 'dm-priya')
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', count: 30, spacingMs: 20, text: 'one line', exact: false }), 1)")
    page.wait_for('document.querySelectorAll("[data-snowdrop=message]").length >= 20')
    quiet(page)
    got = page.eval(MEASURE)
    assert got['nc'] >= 5, f'too few continuation rows to measure: {got}'
    # MessageList.tsx ROW_HEIGHT = 21 (measured 20.6 px for a one-line continuation row; a header row with its group gap is about 50).
    assert 19 <= got['cont'] <= 23, f'a one-line continuation row is {got["cont"]} px, not about the 21 px the list estimates: {got}'


@journey()
def default_layout_is_grouped_without_pictures(page):
    """Out of the box: no density attribute, no profile picture anywhere in the chat, a header per sender change, and the text of every sender starting at one x."""
    page.expect("!document.documentElement.hasAttribute('data-density')", 'the page still carries a density')
    look_at_the_chat(page)
    page.expect(f'document.querySelectorAll({PROFILE_BUTTON!r}).length === 0', 'a picture shows with the default settings')
    page.shot(SHOTS / 'layout-default.png')


@journey(settings=OLD_DENSITY)
def a_stored_density_changes_nothing(page):
    """A stored density (from before the option was removed) is ignored: the same grouped layout, one left edge."""
    look_at_the_chat(page)
    page.expect("!document.documentElement.hasAttribute('data-density')", 'the page still carries a density')


@journey(settings=PICTURES)
def turning_pictures_on_shows_small_ones_in_the_gutter(page):
    """Pictures on: a 16px picture in the gutter of each header row, left of the content column, none on continuation rows, text still at one x."""
    survey = look_at_the_chat(page)
    page.expect(
        f"""(() => {{
          const pics = [...document.querySelectorAll({PROFILE_BUTTON!r})];
          const headers = [...document.querySelectorAll('[data-snowdrop=message]')].filter((r) => r.querySelector('[data-snowdrop=message-author]'));
          return pics.length === headers.length && pics.every((p) => {{
            const r = p.getBoundingClientRect(), c = p.closest('[data-snowdrop=message]').querySelector('[data-snowdrop=message-content]').getBoundingClientRect();
            return r.width <= 18 && r.right <= c.left;
          }});
        }})()""",
        f'pictures are not one small one per header row, in the gutter: {survey}',
    )
    page.shot(SHOTS / 'layout-pictures.png')
