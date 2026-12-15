"""The one message layout (DECISIONS H18): a name-and-time header where the sender changes, the messages underneath at one fixed indent, a 32px profile picture in the gutter of header rows (on unless turned off), and one tight vertical scale. Measured in real WebKitGTK."""
from pathlib import Path

from common import AT_BOTTOM, COMPOSER, JUMP_PILL, LAST_MESSAGE, SCROLLER, emit, fill, is_current, open_conversation, quiet, scroll_to_distance, send
from harness import journey

SHOTS = Path(__file__).parent / 'shots'
NO_PICTURES = {'appearance': {'showAvatars': False}}
# A settings file from before density was removed still opens (the key is ignored).
OLD_DENSITY = {'appearance': {'density': 'compact'}}

PROFILE_IN_ROW = 'button[aria-label$="s profile"]'
PROFILE_BUTTON = f'[data-snowdrop=message] {PROFILE_IN_ROW}'
AVATAR = '[data-avatar]'
# The message pane: every picture of a person in the chat is somewhere inside it.
PANE = '[data-snowdrop=message-pane]'
# Where message text starts, from the row's left edge (the gutter): the same with and without pictures.
TEXT_INDENT = 56

# The rows of the open chat: how many, how many have a header, how many senders, and how many left edges the message text has (from each row's own edge).
# Every px measured here is in layout px: window px divided by the page's zoom (0.9 at the default 100%).
SURVEY = """(() => {
  const Z = parseFloat(getComputedStyle(document.documentElement).zoom);
  const rows = [...document.querySelectorAll('[data-snowdrop=message]')];
  const body = (r) => r.querySelector('[data-snowdrop=message-body]');
  const indent = (r) => Math.round((body(r).getBoundingClientRect().left - r.getBoundingClientRect().left) / Z);
  const lefts = new Set(rows.filter(body).map(indent));
  const headers = rows.filter((r) => r.querySelector('[data-snowdrop=message-author]'));
  const names = new Set(headers.map((r) => r.querySelector('[data-snowdrop=message-author]').textContent));
  return { rows: rows.length, headers: headers.length, names: names.size, indents: [...lefts], continuations: rows.length - headers.length };
})()"""


def look_at_the_chat(page):
    """Opens a group with several senders and checks it is grouped: headers only where the sender changes, one left edge for all text, at the gutter's width."""
    open_conversation(page, 'allotment')
    quiet(page)
    survey = page.eval(SURVEY)
    assert survey['rows'] >= 6, f'too few rows to say anything: {survey}'
    assert survey['names'] >= 2, f'only one sender is visible: {survey}'
    assert survey['continuations'] >= 1, f'nothing is grouped under a header: {survey}'
    assert survey['indents'] == [TEXT_INDENT], f'message text starts at {survey["indents"]} px from the row edge, not at one x of {TEXT_INDENT}: {survey}'
    return survey


MEASURE = """(() => {
  const Z = parseFloat(getComputedStyle(document.documentElement).zoom);
  const med = (xs) => { const s = [...xs].sort((a, b) => a - b); return s[Math.floor(s.length / 2)]; };
  const items = [...document.querySelectorAll('[data-snowdrop=message]')].map((r) => r.parentElement);
  const one = (it) => !it.querySelector('img, video, [data-snowdrop=poll], [role=group][aria-label=Reactions] button, [data-snowdrop=message-quote]');
  const cont = items.filter((it) => !it.hasAttribute('data-group-start') && one(it)).map((it) => it.getBoundingClientRect().height / Z);
  const head = items.filter((it) => it.hasAttribute('data-group-start') && one(it)).map((it) => it.getBoundingClientRect().height / Z);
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


@journey(settings=OLD_DENSITY)
def a_stored_density_changes_nothing(page):
    """A stored density (from before the option was removed) is ignored: the same grouped layout, one left edge."""
    look_at_the_chat(page)
    page.expect("!document.documentElement.hasAttribute('data-density')", 'the page still carries a density')


# Each header row's picture against its row: size, side, top against the name, bottom against the first message line.
PICTURE_FIT = """(() => {
  const Z = parseFloat(getComputedStyle(document.documentElement).zoom);
  const rows = [...document.querySelectorAll('[data-snowdrop=message]')].filter((r) => r.querySelector('[data-snowdrop=message-author]'));
  return rows.map((r) => {
    const p = r.querySelector('button[aria-label$="s profile"]').getBoundingClientRect();
    const a = r.querySelector('button[aria-label$="s profile"] [data-avatar]');
    const c = r.querySelector('[data-snowdrop=message-content]');
    const ct = c.getBoundingClientRect();
    const name = r.querySelector('[data-snowdrop=message-author]');
    const first = r.querySelector('[data-snowdrop=message-body]');
    const line = parseFloat(getComputedStyle(first).lineHeight) * Z;
    const nameTop = name.getBoundingClientRect().top;
    const hasQuote = !!r.querySelector('[data-snowdrop=message-quote]');
    return {
      w: Math.round(p.width / Z), h: Math.round(p.height / Z),
      gutterGap: Math.round((ct.left - p.right) / Z),
      // Top of the picture against the top of the header line (the name's line box).
      topOffset: Math.round((p.top - ct.top) / Z),
      // Bottom of the picture against the bottom of the first message line.
      bottomOffset: Math.round((p.bottom - (first.getBoundingClientRect().top + line)) / Z),
      initials: a.textContent, hasImage: !!a.querySelector('img'), quote: hasQuote, nameTop: Math.round((nameTop - ct.top) / Z),
    };
  });
})()"""


@journey()
def default_layout_has_a_small_picture_beside_each_header(page):
    """Out of the box: no density attribute, one 32px picture in the gutter of each header row (top-aligned with the name), none on continuation rows, the text of every sender at one x."""
    page.expect("!document.documentElement.hasAttribute('data-density')", 'the page still carries a density')
    survey = look_at_the_chat(page)
    pics = page.eval(f'document.querySelectorAll({PROFILE_BUTTON!r}).length')
    assert pics == survey['headers'], f'{pics} pictures for {survey["headers"]} header rows (one each, none on continuation rows): {survey}'
    fits = page.eval(PICTURE_FIT)
    assert fits, 'no header rows to measure'
    for fit in fits:
        assert fit['w'] == 32 and fit['h'] == 32, f'the picture is {fit["w"]}x{fit["h"]}, not 32x32: {fit}'
        assert 4 <= fit['gutterGap'] <= 12, f'the picture is {fit["gutterGap"]} px from the text column, not 4 to 12: {fit}'
        if not fit['quote']:
            assert abs(fit['topOffset']) <= 1, f'the picture is not top-aligned with the header line: {fit}'
        if not fit['hasImage']:
            assert 1 <= len(fit['initials']) <= 2, f'no initials in the picture: {fit}'
    page.shot(SHOTS / 'layout-default.png')


@journey(settings=NO_PICTURES)
def turning_pictures_off_leaves_none_and_the_text_where_it_was(page):
    """Pictures off: not one avatar anywhere in the chat (names stay), a header per sender change, and the text still starts at the same x as with pictures."""
    survey = look_at_the_chat(page)
    page.expect(f'document.querySelectorAll({PROFILE_BUTTON!r}).length === 0', f'a profile button shows with pictures off: {survey}')
    page.expect(f'document.querySelectorAll({PANE + " " + AVATAR!r}).length === 0', 'an avatar shows in the chat with pictures off')
    page.expect(
        "[...document.querySelectorAll('[data-snowdrop=message-author]')].length === " + str(survey['headers']),
        'a name went missing with the pictures',
    )
    page.shot(SHOTS / 'layout-no-pictures.png')


def reply_to_priya(page, text):
    """In Priya's chat: sends a message, replies to hers (from the keyboard), waits for the reply to be sent."""
    open_conversation(page, 'dm-priya')
    send(page, 'a first message')
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('ArrowUp')  # a message from Priya, above ours
    page.wait_for(is_current(1))
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.type_fast(text)
    page.key('Enter')
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes({text!r}) && !{LAST_MESSAGE}.hasAttribute("data-pending") && !!{LAST_MESSAGE}.querySelector("[data-snowdrop=message-quote]")')
    page.key('Escape')
    quiet(page)


@journey(settings=NO_PICTURES)
def a_reply_with_pictures_off_has_no_picture_in_its_quote(page):
    """Pictures off, a reply: its quote header shows the sender's name and text and no picture (not even a colour dot), and nothing else in the chat shows one."""
    reply_to_priya(page, 'the reply with no pictures')
    page.expect(f'document.querySelectorAll({"[data-snowdrop=message-quote] " + AVATAR!r}).length === 0', 'the quote header still shows a picture with pictures off')
    page.expect(f'document.querySelectorAll({PANE + " " + AVATAR!r}).length === 0', 'an avatar shows in the chat with pictures off')
    page.expect('!!document.querySelector("[data-snowdrop=message-quote] button")?.textContent.trim()', 'the quote lost its name and text')
    page.expect('!document.querySelector("[data-quote-connector]")', 'the reply still draws its curve with pictures off: it points at nothing')
    page.shot(SHOTS / 'layout-reply-no-pictures.png')


@journey()
def a_reply_with_pictures_on_has_a_small_picture_in_its_quote(page):
    """Pictures on (the default), a reply: the quote header has one 16px picture of the quoted sender; the reply's own header has the gutter picture."""
    reply_to_priya(page, 'the reply with pictures')
    quote = page.eval(
        '(() => { const q = document.querySelector("[data-snowdrop=message-quote]"); const a = [...q.querySelectorAll("[data-avatar]")];'
        ' return { n: a.length, w: a[0]?.getBoundingClientRect().width / parseFloat(getComputedStyle(document.documentElement).zoom) }; })()'
    )
    assert quote['n'] == 1 and round(quote['w']) == 16, f'the quote header has {quote}, not one 16px picture'
    page.expect(f'!!{LAST_MESSAGE}.querySelector({PROFILE_IN_ROW!r})', 'the reply has no picture in its own gutter')
    page.expect('!!document.querySelector("[data-quote-connector]")', 'the reply has no curve from its picture to the quote')
    page.shot(SHOTS / 'layout-reply.png')


# The vertical rhythm of the list (DECISIONS H18): one scale from the spacing tokens. Every number is a measured px height or gap.
GAPS = """(() => {
  const Z = parseFloat(getComputedStyle(document.documentElement).zoom);
  // Layout px: the window's px divided by the page's zoom.
  const box = (e) => { const b = e.getBoundingClientRect(); return { top: b.top / Z, bottom: b.bottom / Z, left: b.left / Z, height: b.height / Z }; };
  const r = (n) => Math.round(n * 10) / 10;
  const out = {};
  const day = document.querySelector('[data-snowdrop=day-divider]');
  const label = day?.firstElementChild;
  out.day = day && { h: r(box(day).height), labelOffset: r((box(label).top + box(label).height / 2) - (box(day).top + 8 + (box(day).height - 8) / 2)) };
  const fresh = document.querySelector('[data-snowdrop=new-divider]');
  out.fresh = fresh && { h: r(box(fresh).height) };
  const sys = document.querySelector('[data-snowdrop=system-message]');
  out.system = sys && { h: r(box(sys).height), textTop: r(box(sys.querySelector('span:nth-child(2)')).top - box(sys).top), textLeft: r(box(sys.querySelector('span:nth-child(2)')).left - box(sys).left) };
  const starts = [...document.querySelectorAll('[data-snowdrop=message]')].filter((m) => m.parentElement.hasAttribute('data-group-start'));
  out.groupGap = [...new Set(starts.map((m) => r(box(m).top - box(m.parentElement).top)))];
  const conts = [...document.querySelectorAll('[data-snowdrop=message]')].filter((m) => !m.parentElement.hasAttribute('data-group-start'));
  out.contGap = [...new Set(conts.map((m) => r(box(m).top - box(m.parentElement).top)))];
  // Under a day or the unread divider: the next row's item starts where the divider ends.
  const after = (d) => { const next = d?.parentElement?.nextElementSibling; return next ? r(box(next).top - box(d).bottom) : null; };
  out.afterDay = after(day);
  out.afterFresh = after(fresh);
  const react = document.querySelector('[role=group][aria-label=Reactions]');
  const rm = react?.closest('[data-snowdrop=message]');
  const body = rm?.querySelector('[data-snowdrop=message-body]');
  out.reactions = react && body ? r(box(react).top - box(body).bottom) : null;
  const q = document.querySelector('[data-snowdrop=message-quote]');
  const qm = q?.closest('[data-snowdrop=message]');
  const name = qm?.querySelector('[data-snowdrop=message-author]');
  out.quote = q && name ? r(box(name).top - box(q).bottom) : null;
  return out;
})()"""


@journey()
def the_list_keeps_one_tight_vertical_scale(page):
    """Day separator, unread divider, system line, group gaps, reactions and quotes: each measured and pinned, on one scale (8px opens a group, a day, the unread divider or a system line; 4px between things inside a message)."""
    page.eval("__journey.deliver({ conversation: 'dm-ines', count: 3, text: 'while you were away' })")
    page.wait_for("__journey.state().conversations.find((c) => c.key === 'dm-ines').unread >= 3")
    open_conversation(page, 'dm-ines')
    page.wait_for('!!document.querySelector("[data-snowdrop=new-divider]")')
    author, _, _ = page.eval(f'{LAST_MESSAGE}.getAttribute("data-message-id")').rpartition(':')
    sent = int(page.eval('Date.now()')) + 5
    emit(page, 'message', {
        'id': f'{author}:{sent}', 'conversationId': page.eval("__journey.conversationId('dm-ines')"), 'authorId': author,
        'sentAt': sent, 'receivedAt': sent, 'body': 'You blocked this person.', 'systemText': 'You blocked this person.',
        'ranges': [], 'reactions': [], 'attachments': [], 'status': 'read', 'kind': 'system',
    })
    page.wait_for('!!document.querySelector("[data-snowdrop=system-message]")')
    quiet(page)
    page.eval('(document.querySelector("[data-snowdrop=new-divider]").scrollIntoView({ block: "center" }), 1)')
    quiet(page)
    got = page.eval(GAPS)
    page.shot(SHOTS / 'layout-dividers.png')
    assert got['fresh'], f'no unread divider to measure: {got}'
    assert got['system'], f'no system line to measure: {got}'
    assert abs(got['fresh']['h'] - 28) <= 1, f'the unread divider is {got["fresh"]["h"]} px tall, not 28: {got}'
    assert got['afterFresh'] == 0, f'something sits between the unread divider and the next group: {got}'
    assert got['groupGap'] == [8], f'a group opens with {got["groupGap"]} px, not 8: {got}'
    assert got['contGap'] in ([], [0]), f'a continuation row has {got["contGap"]} px above it: {got}'
    assert abs(got['system']['textTop'] - 8) <= 1, f'a system line starts {got["system"]["textTop"]} px below its top, not 8: {got}'
    assert abs(got['system']['textLeft'] - TEXT_INDENT) <= 1, f'a system line\'s text starts {got["system"]["textLeft"]} px from the row edge, not at the message text\'s {TEXT_INDENT}: {got}'
    assert 8 + 16 <= got['system']['h'] <= 8 + 24, f'a system line is {got["system"]["h"]} px tall, not 8 plus one line: {got}'
    assert got['day'], f'no day separator to measure: {got}'
    assert abs(got['day']['h'] - 28) <= 1, f'the day separator is {got["day"]["h"]} px tall, not 28: {got}'
    assert abs(got['day']['labelOffset']) <= 1, f'the day label is not centred on its line: {got}'
    assert got['afterDay'] == 0, f'something sits between the day separator and the next row: {got}'
    assert got['reactions'] is not None, f'no reactions to measure: {got}'
    assert abs(got['reactions'] - 4) <= 1, f'reactions are {got["reactions"]} px under the text, not 4: {got}'
    assert got['quote'] is not None, f'no quote to measure: {got}'
    assert abs(got['quote'] - 4) <= 1, f'a quote is {got["quote"]} px above the name, not 4: {got}'


# The gap between the newest message's bottom edge and the list's visible bottom, in px (layout px: divided by the zoom).
GAP_UNDER_NEWEST = f"""(() => {{
  const m = {LAST_MESSAGE}.getBoundingClientRect();
  const s = document.querySelector({SCROLLER!r}).getBoundingClientRect();
  return Math.round((s.bottom - m.bottom) / parseFloat(getComputedStyle(document.documentElement).zoom) * 10) / 10;
}})()"""
# The list's end padding: the footer under the last row is 20px (--snowdrop-space-6), and a message's box ends where its row does.
END_GAP = 20
# Fractional row heights (and zoom) move the measurement by a pixel or so between cases.
GAP_TOLERANCE = 2


def bottom_gap_journey(page):
    """Measures the gap under the newest message after each way of reaching it: scrolling, focusing it, stepping back to it, jumping to it, sending."""
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    quiet(page)
    gaps = {'scrolled to the end': page.eval(GAP_UNDER_NEWEST)}

    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    quiet(page)
    gaps['focused with Escape from the composer'] = page.eval(GAP_UNDER_NEWEST)

    page.key('ArrowUp')
    page.wait_for(is_current(1))
    page.key('ArrowDown')
    page.wait_for(is_current(0))
    quiet(page)
    gaps['stepped back down onto it'] = page.eval(GAP_UNDER_NEWEST)

    page.scroll(SCROLLER, -900)
    page.wait_for(f'!!document.querySelector({JUMP_PILL!r})')
    page.click(JUMP_PILL)
    page.wait_for(AT_BOTTOM)
    page.wait_for(f'!document.querySelector({JUMP_PILL!r})')
    quiet(page)
    gaps['jumped to the latest'] = page.eval(GAP_UNDER_NEWEST)

    # Part way back to the end (inside the follow slack, the newest message below the fold): focusing it scrolls it into view.
    scroll_to_distance(page, 90)
    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    quiet(page)
    gaps['focused with Escape while scrolled up a little'] = page.eval(GAP_UNDER_NEWEST)

    scroll_to_distance(page, 90)
    page.key('ArrowUp')
    page.wait_for(is_current(1))
    page.key('ArrowDown')
    page.wait_for(is_current(0))
    quiet(page)
    gaps['stepped down onto it from a row above, scrolled up a little'] = page.eval(GAP_UNDER_NEWEST)

    page.click(COMPOSER)
    send(page, 'the gap after a send')
    quiet(page)
    gaps['sent a message'] = page.eval(GAP_UNDER_NEWEST)

    page.key('Escape')
    page.wait_for(is_current(0))
    quiet(page)
    gaps['focused after sending'] = page.eval(GAP_UNDER_NEWEST)
    return gaps


def assert_one_gap(gaps):
    for how, gap in gaps.items():
        assert abs(gap - END_GAP) <= GAP_TOLERANCE, f'the gap under the newest message is {gap} px after "{how}", not the list\'s end padding of about {END_GAP}: {gaps}'


@journey(motion=True)
def the_gap_under_the_newest_message_is_the_same_however_the_list_got_there(page):
    """The list's end keeps one padding under the newest message (20px): at the very end by scrolling, with the message focused from the keyboard, stepped back to, jumped to, and after a send (it sat flush against the composer when focused)."""
    gaps = bottom_gap_journey(page)
    page.shot(SHOTS / 'layout-bottom-gap.png')
    assert_one_gap(gaps)


@journey(motion=True, settings={'appearance': {'zoom': 1.25}})
def the_gap_under_the_newest_message_is_the_same_when_zoomed(page):
    """Zoom 125%: the same one padding (20 layout px) under the newest message in every case."""
    assert_one_gap(bottom_gap_journey(page))


@journey(motion=True)
def the_gap_under_a_sent_message_is_kept_after_many_two_line_rows(page):
    """60 two-line rows (37.1 px each, not a whole number) before a send: a list that rounds each row's height came to rest a few px short of its end after every send, so the padding under the newest message showed only part of its 20px, or none in a long chat (the user saw the sent message flush against the composer). Each of a few sends ends with the full padding."""
    open_conversation(page, 'dm-priya')
    page.eval("return (void __journey.deliver({ conversation: 'dm-priya', count: 60, spacingMs: 10, text: 'first line\\nsecond line' }), 1)")
    page.wait_for(f'{LAST_MESSAGE}?.textContent.includes("second line 60")', 30000)
    page.wait_for(AT_BOTTOM)
    quiet(page)
    page.eval('return (__journey.setSendDelay(800), 1)')
    gaps = {}
    for n in range(3):
        send(page, f'sent after the two-line rows {n}')
        quiet(page)
        gaps[f'send {n + 1}'] = page.eval(GAP_UNDER_NEWEST)
    assert_one_gap(gaps)


# The hovered continuation row's gutter time against its row: px of it left of the row's edge plus the 2px
# selection bar (negative = cut off or under the bar), and px it runs into the message text.
GUTTER_TIME_FIT = """(() => {
  const row = document.querySelector('[data-gutter-probe]');
  const time = row.querySelector('[data-snowdrop=message-time]');
  const content = row.querySelector('[data-snowdrop=message-content]');
  // The widest 12-hour label, whatever the time of day the journey runs at.
  if (time.textContent.includes('M')) time.textContent = '12:58 PM';
  const r = row.getBoundingClientRect(), t = time.getBoundingClientRect(), c = content.getBoundingClientRect();
  return { clear_of_bar: Math.round((t.left - (r.left + 2)) * 10) / 10, into_text: Math.round((t.right - c.left) * 10) / 10,
           shown: getComputedStyle(time).opacity === '1', text: time.textContent };
})()"""


def gutter_time_fits(page):
    open_conversation(page, 'dm-priya')
    fill(page)
    page.wait_for(AT_BOTTOM)
    quiet(page)
    # The newest filler continues Priya's run: no header, so its time is in the gutter.
    page.eval(f'return ({LAST_MESSAGE}.setAttribute("data-gutter-probe", ""), 1)')
    page.hover('[data-gutter-probe]')
    page.wait_for('getComputedStyle(document.querySelector("[data-gutter-probe] [data-snowdrop=message-time]")).opacity === "1"')
    hovered = page.eval(GUTTER_TIME_FIT)
    page.shot(SHOTS / f'layout-gutter-time-{page.eval("return document.documentElement.style.getPropertyValue(\"--snowdrop-font-scale\") || getComputedStyle(document.documentElement).getPropertyValue(\"--snowdrop-font-scale\").trim()")}.png')
    page.click(COMPOSER)
    page.key('Escape')
    page.wait_for(is_current(0))
    quiet(page)
    selected = page.eval(GUTTER_TIME_FIT)
    for how, fit in (('hovered', hovered), ('selected', selected)):
        assert fit['shown'], f'the gutter time is not shown when {how}: {fit}'
        assert fit['clear_of_bar'] >= 1, f'the gutter time "{fit["text"]}" is cut off or under the selection bar when {how}: {fit}'
        assert fit['into_text'] <= 0, f'the gutter time "{fit["text"]}" runs into the message text when {how}: {fit}'


@journey(settings={'appearance': {'clock24h': False}})
def the_gutter_time_fits_beside_the_message_in_12_hour_time(page):
    """A continuation row's time ("10:33 AM") shows whole when the row is hovered or selected: not cut off at the row's edge, not under the selection bar, not over the text."""
    gutter_time_fits(page)


@journey(settings={'appearance': {'clock24h': False, 'fontSize': 24}})
def the_gutter_time_fits_at_the_largest_font_size(page):
    """The same at the largest font size (24 px), where the time is larger too."""
    page.expect('parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--snowdrop-font-scale")) === 1.6', 'the 24 px font size is not applied')
    gutter_time_fits(page)
