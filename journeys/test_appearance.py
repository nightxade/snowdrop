"""Themes and the TUI layout (DECISIONS T4, T5): what is really painted and where it sits, in real WebKitGTK."""
import re
from pathlib import Path

from common import (
    JUMP_PILL,
    LAST_MESSAGE,
    DISTANCE,
    SCROLLER,
    COMPOSER,
    MESSAGE,
    SLACK,
    TUI_SETTINGS,
    click_text,
    colour_of,
    fill,
    is_current,
    open_conversation,
    open_theme_picker,
    quiet,
    select_space,
    send,
    settle,
)
from harness import journey

THEME_TAGS = ('snowdrop-theme', 'snowdrop-plugins', 'snowdrop-custom-css')
BG_CHAT = colour_of('var(--snowdrop-bg-chat)')
SHOTS = Path(__file__).parent / 'shots'


def rgb(text):
    return tuple(int(part) for part in re.findall(r'\d+', text)[:3])


def choose_theme(page, theme_id):
    """Settings > Appearance, the theme's card, then back to the chats (all with real input)."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Appearance')
    open_theme_picker(page)
    page.wait_for(f'!!document.querySelector("[data-theme-card={theme_id}]")')
    settle(page, 200)
    # Whether the three tags are still the last children of <head> as the card is clicked. A lazily loaded
    # stylesheet (a dialog's, the composer's popover) lands after them; the app then moves them back on its next
    # apply, as designed. Only a switch with nothing displaced must leave them alone.
    page.eval('(window.__inPlace = %s.every((id, i, ids) => document.head.children[document.head.children.length - ids.length + i]?.id === id), window.__moves = 0, true)' % (list(THEME_TAGS),))
    # 23 cards in family groups run past one screen: bring the card into view first, as a scroll would.
    page.eval(f'(document.querySelector("[data-theme-card={theme_id}]").scrollIntoView({{ block: "center" }}), true)')
    settle(page, 100)
    page.click(f'[data-theme-card="{theme_id}"]')
    page.wait_for(f'document.documentElement.getAttribute("data-theme") === {theme_id!r}')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')


def chat_paint(page):
    """The pixel painted in an empty strip at the right end of the message list, and the colour the theme says it should be."""
    page.hover('[data-snowdrop=rail]')  # a hovered row is tinted: keep the pointer off the chat
    quiet(page, 6)
    box = page.rect('[data-snowdrop=message-pane]')
    # 24 px in: inside the rows' empty right padding (48 px) and clear of the list's scrollbar, whose thumb
    # can cover the middle of the strip right at the edge (it grows as the list gets shorter).
    return page.pixel(box['x'] + box['w'] - 24, box['y'] + box['h'] / 2), rgb(page.eval(BG_CHAT))


@journey()
def theme_switch_keeps_style_tags_and_repaints(page):
    """Switching theme from Settings never removes or re-adds the three style tags while nothing has displaced them (a WebKitGTK repaint bug), and the chat's computed colour and its painted pixel both change to the new theme's on every switch."""
    open_conversation(page, 'dm-priya')
    before = page.eval(BG_CHAT)
    painted, wanted = chat_paint(page)
    assert painted == wanted, f'dusk is not painted as it says: {painted} vs {wanted}'

    page.eval(
        '(window.__moves = 0, window.__tags = %s.map((id) => document.getElementById(id)),'
        ' new MutationObserver((records) => { for (const r of records) for (const n of [...r.addedNodes, ...r.removedNodes]) if (n.nodeName === "STYLE" && %s.includes(n.id)) window.__moves++; })'
        '   .observe(document.head, { childList: true }), true)' % (list(THEME_TAGS), list(THEME_TAGS))
    )
    choose_theme(page, 'linen')
    quiet(page)
    painted, wanted = chat_paint(page)
    assert painted == wanted, f'linen: painted {painted}, the theme says {wanted}'
    assert page.eval(BG_CHAT) != before, 'the computed colour did not change'
    assert painted != rgb(before), 'the chat is still painted with the old theme'

    undisplaced = 0
    for theme_id in ('midnight', 'linen', 'dusk', 'midnight', 'dusk'):
        choose_theme(page, theme_id)
        quiet(page)
        if page.eval('window.__inPlace'):
            undisplaced += 1
            page.expect('window.__moves === 0', 'a style tag was detached or added again by a switch with nothing displaced')
        page.expect(
            f'window.__tags.every((t, i) => t === document.getElementById({list(THEME_TAGS)!r}[i]) && t.isConnected)',
            'a style tag is no longer the one that was there',
        )
        painted, wanted = chat_paint(page)
        assert painted == wanted, f'{theme_id}: painted {painted}, the theme says {wanted}'
    page.expect(f'{BG_CHAT} === {before!r}')
    assert undisplaced >= 2, f'only {undisplaced} switches found the tags in place: the no-move check hardly ran'


FAMILIES = ['Snowdrop', 'Rosé Pine', 'Catppuccin', 'Gruvbox', 'Nord', 'Everforest', 'Tokyo Night', 'Dracula', 'Kanagawa']
GROUP_NAMES = (
    '[...document.querySelectorAll("[role=radiogroup] [role=group]")]'
    '.map((g) => document.getElementById(g.getAttribute("aria-labelledby")).textContent)'
)


@journey()
def themes_are_grouped_by_family_and_every_new_family_repaints(page):
    """Settings > Appearance shows the 23 themes in family groups (Snowdrop's four first, variants of a family side by side); choosing a theme from a palette family, dark or light, paints the chat with that theme's own background and sets its accent, and Dusk comes back."""
    open_conversation(page, 'dm-priya')
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Appearance')
    open_theme_picker(page)
    settle(page, 200)
    page.expect('document.querySelectorAll("[data-theme-card]").length === 23', 'not all 23 built-in themes are offered')
    assert page.eval(GROUP_NAMES) == FAMILIES, page.eval(GROUP_NAMES)
    first, second = page.rect('[data-theme-card=rose-pine]'), page.rect('[data-theme-card=rose-pine-moon]')
    assert abs(first['y'] - second['y']) < 2 and second['x'] > first['x'], 'the variants of a family are not side by side'
    SHOTS.mkdir(exist_ok=True)
    page.shot(SHOTS / 'themes-picker.png')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')

    for theme_id in ('rose-pine', 'catppuccin-latte', 'gruvbox-dark', 'kanagawa-lotus', 'tokyo-night-day', 'nord', 'dusk'):
        choose_theme(page, theme_id)
        quiet(page)
        painted, wanted = chat_paint(page)
        assert painted == wanted, f'{theme_id}: painted {painted}, the theme says {wanted}'
        page.expect(f'document.documentElement.getAttribute("data-theme") === {theme_id!r}')
        if theme_id in ('rose-pine', 'catppuccin-latte'):
            page.shot(SHOTS / f'themes-{theme_id}.png')
    page.expect('document.documentElement.getAttribute("data-theme") === "dusk"')


# ------------------------------------------------------------------ T5

PANES = ('rail', 'sidebar', 'user-panel', 'composer')
RECT = 'const r = (e) => { if (!e) return null; const b = e.getBoundingClientRect(); return { l: b.left, t: b.top, w: b.width, h: b.height }; };'


@journey(settings=TUI_SETTINGS)
def tui_regions_are_boxed_and_titled(page):
    """The TUI shell: the rail, sidebar, user panel and composer each have a 1px solid border, a title drawn in the top edge (above it, not clipped inside), monospace type and small corners; the chat's title tag sits on its header's top edge; the status line fills the bottom."""
    open_conversation(page, 'dm-priya')
    page.expect('document.documentElement.getAttribute("data-shell") === "tui"')
    mono = page.eval(
        '(() => { const p = document.createElement("span"); p.style.fontFamily = "var(--snowdrop-font-mono)"; document.body.appendChild(p);'
        ' const f = getComputedStyle(p).fontFamily; p.remove(); return f; })()'
    )
    page.expect(f'getComputedStyle(document.body).fontFamily === {mono!r}', 'the TUI shell is not monospace')
    for pane in PANES:
        sel = f'[data-snowdrop={pane}]'
        page.expect(
            f"""(() => {{
              const e = document.querySelector({sel!r}), s = getComputedStyle(e), t = getComputedStyle(e, '::before');
              const title = e.getAttribute('data-pane-title');
              return !!title && Math.round(parseFloat(s.borderTopWidth)) === 1 && s.borderTopStyle === 'solid' && parseFloat(s.borderTopLeftRadius) <= 4
                && t.content.startsWith('"' + title) && t.position === 'absolute' && parseFloat(t.top) < 0 && parseFloat(t.left) > 0;
            }})()""",
            f'{pane} is not a titled box',
        )
    # The chat's title sits across its header's top edge, not inside the header.
    page.expect(
        """(() => {
          const tag = document.querySelector('[data-snowdrop=chat-title-tag]'), head = document.querySelector('[data-snowdrop=chat-header]');
          const a = tag.getBoundingClientRect(), b = head.getBoundingClientRect();
          return tag.textContent.length > 0 && a.top < b.top + 1 && a.bottom > b.top && a.left >= b.left;
        })()""",
        "the chat's title is not on the top edge of its box",
    )
    page.expect(
        """(() => { const s = document.querySelector('[data-snowdrop=status-line]').getBoundingClientRect();
          return Math.abs(s.bottom - innerHeight) < 2 && s.width > innerWidth - 2 && s.height > 10; })()"""
    )


@journey(settings=TUI_SETTINGS)
def tui_messages_sit_in_aligned_columns(page):
    """The TUI shell: every message row has its time, author and text starting at the same x as every other row, and unread counts in the sidebar read [n]."""
    open_conversation(page, 'dm-priya')
    quiet(page)
    page.expect(
        """(() => {
          const rows = [...document.querySelectorAll('[data-snowdrop=message]')];
          if (rows.length < 4) return false;
          const left = (sel) => new Set(rows.map((m) => m.querySelector(sel)).filter(Boolean).map((e) => Math.round(e.getBoundingClientRect().left)));
          return left('[data-snowdrop=message-time]').size === 1 && left('[data-snowdrop=message-author]').size === 1 && left('[data-snowdrop=message-body]').size === 1;
        })()""",
        'the message columns do not line up',
    )
    page.expect(
        """(() => {
          const badges = [...document.querySelectorAll('[data-variant=count], [data-variant=mention]')];
          return badges.length > 0 && badges.every((b) => /^\\d+\\+?$/.test(b.textContent.trim())
            && getComputedStyle(b, '::before').content === '"["' && getComputedStyle(b, '::after').content === '"]"');
        })()""",
        'an unread count does not read [n]',
    )


@journey(settings=TUI_SETTINGS)
def tui_spaces_show_their_whole_name_and_mentions(page):
    """The TUI shell: a space's name is written out in the rail, beside its count of mentions ([n]), and both are on screen."""
    open_conversation(page, 'dm-priya')
    page.wait_for('!!document.querySelector("[data-snowdrop=rail] [data-variant=mention]")')
    quiet(page)
    page.expect(
        """(() => {
          const rail = document.querySelector('[data-snowdrop=rail]').getBoundingClientRect();
          const badge = document.querySelector('[data-snowdrop=rail] [data-variant=mention]'), seen = badge.getBoundingClientRect();
          const button = badge.closest('[data-tone]').querySelector('button'), style = getComputedStyle(button), before = getComputedStyle(button, '::before');
          const pen = document.createElement('canvas').getContext('2d');
          pen.font = `${before.fontWeight} ${before.fontSize} ${before.fontFamily}`;
          const name = pen.measureText('● ' + button.getAttribute('data-rail-label')).width;
          const room = button.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
          return seen.width > 0 && seen.right <= rail.right && seen.left >= button.getBoundingClientRect().right && name <= room;
        })()""",
        "a space's name is cut, or its mentions are out of view",
    )


@journey(settings=TUI_SETTINGS)
def tui_replies_show_what_they_answer(page):
    """The TUI shell: above a reply stands who and what it answers, in the text column (`└ Name: text`), not the corner alone."""
    open_conversation(page, 'dm-priya')
    send(page, 'the words it answers')
    page.key('Escape')
    page.wait_for(is_current(0))
    page.key('r')
    page.wait_for('!!document.querySelector("[data-snowdrop=reply-bar]")')
    page.type_fast('an answer')
    page.key('Enter')
    page.wait_for(f'!!{LAST_MESSAGE}?.querySelector("[data-snowdrop=message-quote]")')
    quiet(page)
    page.expect(
        f"""(() => {{
          const quote = {LAST_MESSAGE}.querySelector('[data-snowdrop=message-quote]'), text = {LAST_MESSAGE}.querySelector('[data-snowdrop=message-body]');
          const parts = [...quote.querySelectorAll('button > span')].filter((e) => e.getBoundingClientRect().width > 0);
          return parts.length === 2 && getComputedStyle(parts[0], '::after').content === '":"' && parts[1].textContent === 'the words it answers'
            && Math.abs(quote.getBoundingClientRect().left - text.getBoundingClientRect().left) < 2;
        }})()""",
        'a reply does not show what it answers',
    )


@journey(settings=TUI_SETTINGS)
def tui_jump_chip_sits_in_the_corner(page):
    """The TUI shell: with the list scrolled up and a new message in, the jump-to-latest control is a small chip in the message pane's bottom-right corner, not a bar."""
    open_conversation(page, 'dm-priya')
    fill(page, count=60)
    # (The TUI list has padding below its last row, so its resting distance from the end is not 0.)
    page.eval(f'const s = document.querySelector({SCROLLER!r}); s.scrollTop = s.scrollHeight - s.clientHeight - {page.eval(SLACK)} - 100; return 1;')
    page.wait_for(f'{DISTANCE} > {page.eval(SLACK)} + 50')
    quiet(page)
    page.eval("__journey.deliver({ conversation: 'dm-priya', text: 'one more' })")
    page.wait_for(f'!!document.querySelector({JUMP_PILL!r})')
    quiet(page)
    page.expect(
        f"""(() => {{
          const chip = document.querySelector({JUMP_PILL!r}).getBoundingClientRect();
          const pane = document.querySelector('[data-snowdrop=message-pane]').getBoundingClientRect();
          return chip.width < 200 && chip.height < 40 && pane.right - chip.right < 40 && pane.bottom - chip.bottom < 40 && chip.left > pane.left + pane.width / 2;
        }})()""",
        'the jump chip is not a small chip in the bottom-right corner',
    )


@journey(settings=TUI_SETTINGS)
def tui_opening_an_unread_chat_reads_it(page):
    """The TUI shell, whose message list is padded: a chat with unread messages, opened at its newest message, is marked read (the newest row is on screen, though the list rests short of its scroll end)."""
    open_conversation(page, 'dm-oren')
    unread = "__journey.state().conversations.find((c) => c.key === 'dm-priya').unread"
    page.eval("__journey.deliver({ conversation: 'dm-priya', count: 3, spacingMs: 50, text: 'while away' })")
    page.wait_for(f'{unread} === 3')
    open_conversation(page, 'dm-priya')
    page.wait_for(f'{unread} === 0', 3000)


@journey(
    settings={'appearance': {'zoom': 1.5}},
)
def zoomed_header_buttons_stay_inside_the_window(page):
    """Zoom 150% and an 800 px window: every button of the chat header is inside the window."""
    open_conversation(page, 'dm-priya')
    page.resize(800, 800)
    settle(page, 600)
    inside = '[...document.querySelectorAll("[data-snowdrop=chat-header] button")].every((b) => b.getBoundingClientRect().right <= innerWidth + 1)'
    page.expect(inside, 'a header button is outside the window')


# The page at a zoom: as tall and wide as the window (nothing to scroll, nothing cut off or left empty),
# the composer near the window's bottom edge, the chat reaching its right edge (the TUI insets its panes ~12 px).
FILLS_WINDOW = """(() => {
  const d = document.documentElement, app = document.querySelector('[data-snowdrop=app]').getBoundingClientRect();
  const pane = document.querySelector('[data-snowdrop=message-pane]').getBoundingClientRect();
  const composer = document.querySelector('[data-snowdrop=composer]').getBoundingClientRect();
  const problems = [];
  if (d.scrollHeight !== d.clientHeight) problems.push('page scrolls vertically: ' + d.scrollHeight + ' > ' + d.clientHeight);
  if (d.scrollWidth !== d.clientWidth) problems.push('page scrolls sideways: ' + d.scrollWidth + ' > ' + d.clientWidth);
  if (Math.abs(app.bottom - innerHeight) > 1 || Math.abs(app.right - innerWidth) > 1) problems.push('app is ' + app.right + ' x ' + app.bottom + ' in a ' + innerWidth + ' x ' + innerHeight + ' window');
  if (composer.bottom > innerHeight + 1 || innerHeight - composer.bottom > 48) problems.push('composer bottom is ' + composer.bottom + ' in a window ' + innerHeight + ' tall');
  if (pane.right > innerWidth + 1 || innerWidth - pane.right > 16) problems.push('chat right edge is ' + pane.right + ' in a window ' + innerWidth + ' wide');
  return problems.join('; ');
})()"""


def fills_window(page, width, height):
    open_conversation(page, 'dm-priya')
    page.resize(width, height)
    quiet(page)
    page.expect(f'{FILLS_WINDOW} === ""', 'the page does not fill the window: ' + str(page.eval(FILLS_WINDOW)))


@journey(settings={'appearance': {'zoom': 1.25}})
def zoomed_in_page_fills_the_window(page):
    """Zoom 125% in a 1280 x 800 window: the page is exactly the window (no scroll), the composer sits at its bottom edge, the chat at its right edge (T18: body's `min-height: 100dvh` is in unscaled px, which the zoom then scaled, so the page was 1.25 windows tall and the composer below the fold)."""
    fills_window(page, 1280, 800)


@journey(settings={'appearance': {'zoom': 0.8}})
def zoomed_out_page_fills_the_window(page):
    """Zoom 80% in a 1280 x 800 window: the page is exactly the window, with no empty band at the bottom or the right (T18)."""
    fills_window(page, 1280, 800)


def window_units_measure_the_window(page):
    open_conversation(page, 'dm-priya')
    size = page.eval('''const e = document.createElement('div');
      e.style.cssText = 'position:fixed;left:0;top:0;width:calc(100 * var(--snowdrop-vw));height:calc(100 * var(--snowdrop-vh))';
      document.body.append(e); const r = e.getBoundingClientRect(); e.remove(); return [r.width / innerWidth, r.height / innerHeight];''')
    assert all(abs(part - 1) < 0.01 for part in size), f'100 window units are {size} of the window'


@journey(settings={'appearance': {'zoom': 1.5}})
def window_units_measure_the_window_zoomed_in(page):
    """Zoom 150%: the units dialogs and pickers are sized with are percents of the real window (WebKitGTK 2.52 divides viewport units by the zoom itself, so they came out a quarter short)."""
    window_units_measure_the_window(page)


@journey(settings={'appearance': {'zoom': 0.67}})
def window_units_measure_the_window_zoomed_out(page):
    """Zoom 67%: the same units, which came out taller than the window."""
    window_units_measure_the_window(page)


@journey(settings={'appearance': {'zoom': 1.5}})
def zoomed_page_fills_a_narrow_window(page):
    """Zoom 150% in an 800 x 800 window (the narrow layout): the page is exactly the window (T18)."""
    fills_window(page, 800, 800)


@journey(settings={'appearance': {'zoom': 1.25, 'shell': 'tui'}})
def tui_zoomed_in_page_fills_the_window(page):
    """The TUI shell at zoom 125%: the page is exactly the window (T18)."""
    fills_window(page, 1280, 800)


@journey(settings={'appearance': {'zoom': 0.8, 'shell': 'tui'}})
def tui_zoomed_out_page_fills_the_window(page):
    """The TUI shell at zoom 80%: the page is exactly the window (T18)."""
    fills_window(page, 1280, 800)


# Every box matching `selector` lies inside the window, and there is at least one.
def inside_window(selector):
    return f"""(() => {{
  const boxes = [...document.querySelectorAll({selector!r})].map((e) => e.getBoundingClientRect());
  return boxes.length > 0 && boxes.every((b) => b.width > 0 && b.left >= -1 && b.top >= -1 && b.right <= innerWidth + 1 && b.bottom <= innerHeight + 1);
}})()"""


@journey(settings={'appearance': {'zoom': 1.5}})
def modals_toasts_and_drawers_stay_inside_the_window_zoomed_in(page):
    """Zoom 150%: the Keyboard shortcuts dialog and a toast lie wholly inside a 1280 x 800 window, and so does the navigation drawer once the window is narrowed to 800 px (T18: surfaces size by the zoom-aware tokens, not window units)."""
    open_conversation(page, 'dm-priya')
    page.key('/', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    quiet(page)
    page.expect(inside_window('[role=dialog]'), 'the dialog is not inside the window')
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=dialog]")')
    page.eval("return (__journey.toast('hello'), 1)")
    page.wait_for('!!document.querySelector("[data-sonner-toast]")')
    quiet(page)
    page.expect(inside_window('[data-sonner-toast]'), 'the toast is not inside the window')
    page.resize(800, 800)
    page.click('[data-snowdrop=chat-header] button[aria-label^="Open navigation"]')
    page.wait_for('!!document.querySelector("[data-snowdrop=drawer]")')
    quiet(page)
    page.expect(inside_window('[data-snowdrop=drawer]'), 'the drawer is not inside the window')


@journey(settings={'appearance': {'zoom': 1.5}})
def top_placed_dialog_stays_inside_the_window_zoomed_in(page):
    """Zoom 150% in a 1280 x 800 window: the New message dialog, opened 14% down the window, lies wholly inside it."""
    open_conversation(page, 'dm-priya')
    page.key('n', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    quiet(page)
    page.expect(inside_window('[role=dialog]'), 'the dialog is not inside the window')


# How far a floating surface is from its trigger: 0 when the boxes touch or overlap, else the gap's size.
NEXT_TO_TRIGGER = """(floating, trigger) => {
  const f = floating.getBoundingClientRect(), t = trigger.getBoundingClientRect();
  const inside = f.left >= -1 && f.top >= -1 && f.right <= innerWidth + 1 && f.bottom <= innerHeight + 1;
  const dx = Math.max(f.left - t.right, t.left - f.right, 0), dy = Math.max(f.top - t.bottom, t.top - f.bottom, 0);
  return inside && dx + dy <= 24 * parseFloat(getComputedStyle(document.documentElement).zoom);
}"""


def lands_next_to(page, floating, trigger, what):
    """The floating surface is inside the window and within a few px of its trigger (Radix measures in window px under the CSS zoom)."""
    page.expect(
        f'({NEXT_TO_TRIGGER})(document.querySelector({floating!r}), document.querySelector({trigger!r}))',
        f'{what} is outside the window or away from its trigger',
    )


STICKERS_BUTTON = '[data-snowdrop=composer] button[aria-label="Stickers"]'


def popovers_land_next_to_their_triggers(page):
    open_conversation(page, 'dm-priya')
    page.resize(1280, 800)
    quiet(page)
    page.click(STICKERS_BUTTON)
    page.wait_for('!!document.querySelector("[data-snowdrop=sticker-picker]")')
    quiet(page)
    lands_next_to(page, '[data-radix-popper-content-wrapper]', STICKERS_BUTTON, 'the sticker picker')
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-snowdrop=sticker-picker]")')
    # A message in the middle of the window (the last may sit under the composer while the list settles).
    middle = page.eval(
        f'[...document.querySelectorAll({MESSAGE!r})].find((e) => {{ const r = e.getBoundingClientRect(); return r.top > innerHeight * 0.3 && r.bottom < innerHeight * 0.6; }})?.getAttribute("data-message-id")'
    )
    page.hover(f'[data-message-id="{middle}"]')
    more = '[data-snowdrop=hover-bar] button[aria-label="More"]'
    page.wait_for(f'!!document.querySelector({more!r})')
    page.click(more)
    page.wait_for('!!document.querySelector("[role=menu]")')
    quiet(page)
    lands_next_to(page, '[role=menu]', more, "the message's menu")
    page.key('Escape')
    page.wait_for('!document.querySelector("[role=menu]")')
    emoji = '[data-snowdrop=composer] button[aria-label="Emoji"]'
    page.click(emoji)
    page.wait_for('!!document.querySelector("[aria-label=\'Emoji picker\']")')
    quiet(page)
    lands_next_to(page, "[aria-label='Emoji picker']", emoji, 'the emoji picker')
    page.key('Escape')
    page.wait_for('!document.querySelector("[aria-label=\'Emoji picker\']")')
    page.click(COMPOSER)
    page.type(':smi')  # emoji suggestions, in any chat
    page.wait_for('!!document.querySelector("[data-snowdrop=autocomplete]")')
    quiet(page)
    lands_next_to(page, '[data-snowdrop=autocomplete]', COMPOSER, 'the emoji suggestions')


@journey(settings={'appearance': {'zoom': 1.25}})
def popovers_land_next_to_their_triggers_zoomed_in(page):
    """Zoom 125%: the sticker picker, a message's More menu, the emoji picker and the emoji suggestions are inside the window and next to their triggers (T18)."""
    popovers_land_next_to_their_triggers(page)


@journey(settings={'appearance': {'zoom': 0.8}})
def popovers_land_next_to_their_triggers_zoomed_out(page):
    """Zoom 80%: the sticker picker, a message's More menu, the emoji picker and the emoji suggestions are inside the window and next to their triggers (T18)."""
    popovers_land_next_to_their_triggers(page)


@journey(settings=TUI_SETTINGS)
def tui_side_sheets_are_inset_panes_with_whole_titles(page):
    """The TUI shell in a window under 1100 px: the member list and the search panel are sheets; each is a bordered pane inset from the window's edges with its title chip whole (the members title was cut off at the top of the window, the search sheet had no title or pane border)."""
    page.resize(960, 800)  # 1067 layout px at the default zoom: below the 1100 breakpoint
    open_conversation(page, 'allotment')
    page.click('[data-snowdrop=member-toggle]')
    page.wait_for('!!document.querySelector("[data-snowdrop=members]")')
    settle(page, 500)
    page.key('Escape')
    page.wait_for('!document.querySelector("[data-snowdrop=members]")')
    for pane, sel in (('members', '[data-snowdrop=members]'), ('search', '[data-snowdrop=search-panel]')):
        if pane == 'members':
            page.click('[data-snowdrop=member-toggle]')
        else:
            page.click(COMPOSER)
            page.key('f', ['ctrl'])
        page.wait_for(f'!!document.querySelector({sel!r})')
        settle(page, 500)
        page.expect(
            f"""(() => {{ const a = document.querySelector({sel!r}), s = getComputedStyle(a), t = getComputedStyle(a, '::before'), r = a.getBoundingClientRect();
              return a.getAttribute('data-pane-title') === {pane!r} && Math.round(parseFloat(s.borderTopWidth)) === 1 && Math.round(parseFloat(s.borderLeftWidth)) === 1
                && r.top + parseFloat(t.top) >= 0 && r.top >= 4 && innerHeight - r.bottom >= 4 && innerWidth - r.right >= 4; }})()""",
            f'the {pane} sheet is not an inset titled pane',
        )
        page.key('Escape')
        page.wait_for(f'!document.querySelector({sel!r})')


@journey(settings={'appearance': {'zoom': 1.25}})
def clicking_the_composer_zoomed_in_places_the_caret(page):
    """Zoom 125%: a click that moves focus from a button into the composer leaves a caret there, so typing
    goes in (WebKitGTK focuses a field clicked above 100% zoom without placing a selection; P17)."""
    open_conversation(page, 'dm-priya')
    page.eval('(() => { document.querySelector(\'[data-snowdrop=composer] button[aria-label="Emoji"]\').focus(); return 1; })()')
    page.click(COMPOSER)
    page.type('hello')
    page.wait_for(f'document.querySelector({COMPOSER!r}).value === "hello"', 3000)


# ------------------------------------------------------------------ T2

TRIAL_THEME = '{"name":"Trial","kind":"dark","tokens":{"accent":"#ff0000"},"css":"[data-snowdrop=message]{outline:1px solid red}"}'
# The trial bar lives in a shadow root on this host (open in the journey build), out of reach of the page's CSS.
BAR_HOST = '[data-probation-host]'


def bar_element(question):
    """A JS expression for the trial bar asking `question` (null when there is none)."""
    return f'document.querySelector({BAR_HOST!r})?.shadowRoot?.querySelector(\'[role=alertdialog][aria-label="{question}"]\')'


def click_bar_button(page, label):
    """Clicks the trial bar's button with this label (a real click, through the shadow root)."""
    page.eval(
        f'const root = document.querySelector({BAR_HOST!r}).shadowRoot;'
        ' for (const e of root.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const hit = [...root.querySelectorAll("button")].find((b) => b.textContent.trim() === {label!r});'
        ' if (!hit) throw new Error("nothing to click"); hit.setAttribute("data-journey-pick", ""); return 1;'
    )
    page.click(f'{BAR_HOST} >>> [data-journey-pick]')


KEEP_BAR = bar_element('Keep this theme?')


def import_trial_theme(page, text):
    """Settings > Themes, a theme file chosen (the file picker is a native dialog: the input gets the file)."""
    page.eval(
        'const input = document.querySelector("input[type=file]"); const files = new DataTransfer();'
        f' files.items.add(new File([{text!r}], "theme.json", {{ type: "application/json" }}));'
        ' input.files = files.files; input.dispatchEvent(new Event("change", { bubbles: true })); return 1'
    )


@journey()
def a_theme_picked_during_an_import_trial_stays_when_leaving_the_page(page):
    """Settings > Themes, a theme with CSS imported (on probation), then Linen picked, then another settings page: the user's pick (Linen) stays; only the imported theme goes (T2)."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', 'Themes')
    page.wait_for('!!document.querySelector("input[type=file]")')
    import_trial_theme(page, TRIAL_THEME)
    page.wait_for(f'!!{KEEP_BAR}')
    page.eval('const card = document.querySelector("[data-theme-card=linen]"); card.scrollIntoView({ block: "center" }); return 1')
    page.click('[data-theme-card=linen]')
    page.wait_for('document.documentElement.dataset.theme === "linen"')
    click_text(page, '[role=dialog] nav button', 'Appearance')
    quiet(page)
    page.expect('document.documentElement.dataset.theme === "linen"', 'the theme the user picked was replaced')


@journey()
def reimporting_a_theme_during_its_trial_does_not_keep_it(page):
    """Settings > Themes, a theme with CSS imported (on probation) and the same id imported again (Replace theme), then another settings page: nothing was kept, so Dusk is back and no imported theme remains (T2)."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', 'Themes')
    page.wait_for('!!document.querySelector("input[type=file]")')
    import_trial_theme(page, TRIAL_THEME)
    page.wait_for(f'!!{KEEP_BAR}')
    import_trial_theme(page, TRIAL_THEME.replace('red', 'blue'))
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Replace theme")')
    click_text(page, '[role=dialog] button', 'Replace theme')
    page.wait_for(f'!!{KEEP_BAR}')
    click_text(page, '[role=dialog] nav button', 'Appearance')
    quiet(page)
    page.expect('document.documentElement.dataset.theme === "dusk" && !document.querySelector("[data-theme-card=trial]")', 'an imported theme that was never kept is still applied')


# ------------------------------------------------------------------ T-series: Custom CSS probation

CSS_TAG = '(document.getElementById("snowdrop-custom-css")?.textContent ?? "")'
KEEP_STYLES = bar_element('Keep these styles?')


@journey()
def custom_css_edits_stay_only_on_keep(page):
    """Settings > Custom CSS, a rule typed: it applies live under a "Keep these styles?" bar; Keep makes it stay, a later edit reverted goes back to the kept one, and leaving the page mid-trial reverts too."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', 'Custom CSS')
    page.wait_for('!!document.querySelector("textarea[aria-label=\\"Custom CSS\\"]")')
    page.click('textarea[aria-label="Custom CSS"]')
    page.type_fast('i{top:11px}')
    page.wait_for(f'!!{KEEP_STYLES} && {CSS_TAG}.includes("11px")')
    click_bar_button(page, 'Keep')
    page.wait_for(f'!{KEEP_STYLES}')
    page.click('textarea[aria-label="Custom CSS"]')
    page.type_fast('b{top:22px}')
    page.wait_for(f'!!{KEEP_STYLES} && {CSS_TAG}.includes("22px")')
    click_bar_button(page, 'Revert')
    page.wait_for(f'!{KEEP_STYLES} && !{CSS_TAG}.includes("22px")')
    page.expect(f'{CSS_TAG}.includes("11px")', 'the kept CSS was lost')
    page.click('textarea[aria-label="Custom CSS"]')
    page.type_fast('u{top:33px}')
    page.wait_for(f'{CSS_TAG}.includes("33px")')
    click_text(page, '[role=dialog] nav button', 'Appearance')
    page.wait_for(f'!{CSS_TAG}.includes("33px")')
    page.expect(f'{CSS_TAG}.includes("11px")', 'leaving the page lost the kept CSS')


# The trial bar as the user sees it: its own two labels, on screen, nothing added or hidden, and the first thing under the pointer.
BAR_SHOWS_ITS_OWN_LABELS = (
    '(() => { const bar = ' + KEEP_STYLES + '; const host = document.querySelector(' + repr(BAR_HOST) + '); if (!bar || !host) return false;'
    ' const buttons = [...bar.querySelectorAll("button")];'
    ' const hostStyle = getComputedStyle(host);'
    ' return buttons.map((b) => b.textContent.trim()).join() === "Keep,Revert"'
    ' && hostStyle.visibility === "visible" && hostStyle.opacity === "1" && hostStyle.display === "block"'
    ' && buttons.every((b) => { const r = b.getBoundingClientRect();'
    ' return r.width > 0 && r.height > 0 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight'
    ' && document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === host'
    ' && getComputedStyle(b, "::after").content === "none" && getComputedStyle(b, "::before").content === "none"'
    ' && parseFloat(getComputedStyle(b).fontSize) > 0; }); })()'
)


@journey()
def custom_css_on_trial_cannot_relabel_the_keep_bar(page):
    """Custom CSS that tries to hide the "Keep these styles?" bar, move it, and swap what its two buttons say: the bar still shows each button's own label where it was, so the trial's safety net cannot be turned around."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', 'Custom CSS')
    page.wait_for('!!document.querySelector("textarea[aria-label=\\"Custom CSS\\"]")')
    page.click('textarea[aria-label="Custom CSS"]')
    page.type_fast('[data-probation-host]{display:none!important;opacity:0!important;visibility:hidden!important;font-size:0!important;transform:translateY(-999px)!important;filter:blur(9px)!important;clip-path:inset(50%)!important;position:static!important}[data-probation-host] button{font-size:0!important}[data-probation-host] button:first-of-type::after{content:"Revert"}[role=alertdialog] button{font-size:0!important}')
    page.wait_for(f'!!{KEEP_STYLES} && {CSS_TAG}.includes("Revert")')
    page.expect(BAR_SHOWS_ITS_OWN_LABELS, 'a rule in the CSS on trial changed what the bar\'s buttons say')


@journey()
def toast_does_not_move_with_reduce_motion_on(page):
    """The app's Reduce motion is on (as in every journey): a toast that appears has no transition (0 s), like the rest of the app."""
    open_conversation(page, 'dm-priya')
    page.eval("return (__journey.toast('hello'), 1)")
    page.wait_for('!!document.querySelector("[data-sonner-toast]")')
    page.eval(
        'const secs = (s) => Math.max(...s.split(",").map((x) => parseFloat(x) * (x.trim().endsWith("ms") ? 0.001 : 1)));'
        ' window.__toastMotion = secs(getComputedStyle(document.querySelector("[data-sonner-toast]")).transitionDuration); return 1;'
    )
    page.expect('window.__toastMotion === 0', 'the toast still has a ' + str(page.eval('window.__toastMotion')) + ' s transition')


@journey()
def reduce_motion_on_leaves_no_element_with_a_transition(page):
    """The app's Reduce motion is on (as in every journey): no element in the open chat, the sidebar or the header has a transition or an animation longer than a frame."""
    open_conversation(page, 'dm-priya')
    page.eval(
        'const secs = (s) => Math.max(...s.split(",").map((x) => parseFloat(x) * (x.trim().endsWith("ms") ? 0.001 : 1)));'
        ' window.__slowest = Math.max(...[...document.querySelectorAll("*")].map((e) => { const c = getComputedStyle(e); return Math.max(secs(c.transitionDuration), secs(c.animationDuration)); })); return 1;'
    )
    page.expect('window.__slowest < 0.001', 'something still moves for ' + str(page.eval('window.__slowest')) + ' s')


# The zoom level's pill, with the box of the composer: [top, bottom, left, right] of each, and the window's height.
ZOOM_PILL = """(() => {
  const pill = document.querySelector('[data-snowdrop=zoom-notice] span');
  if (!pill) return null;
  const p = pill.getBoundingClientRect(), c = document.querySelector('[data-snowdrop=composer]').getBoundingClientRect();
  return { top: p.top, bottom: p.bottom, overlapsComposer: p.bottom > c.top && p.top < c.bottom && p.right > c.left && p.left < c.right, height: innerHeight };
})()"""


@journey()
def the_zoom_level_shows_at_the_top_of_the_window(page):
    """Ctrl+= in a chat: the zoom level's pill shows near the top edge of the window, inside it, and clear of the composer (it sat over the composer's placeholder at the bottom)."""
    open_conversation(page, 'dm-priya')
    page.key('equal', ['ctrl'])
    page.wait_for(f'{ZOOM_PILL} !== null')
    box = page.eval(f'return {ZOOM_PILL}')
    page.expect(f'(() => {{ const b = {ZOOM_PILL}; return b.top >= 0 && b.bottom <= b.height * 0.2; }})()', f'the zoom pill is not at the top of the window: {box}')
    page.expect(f'!{ZOOM_PILL}.overlapsComposer', f'the zoom pill covers the composer: {box}')
    page.key('0', ['ctrl'])


@journey()
def drastic_quiet_buttons_are_red(page):
    """Block, a quiet button on the card of a person, is written in the colour of danger."""
    select_space(page, 'Climbing')
    open_conversation(page, 'crux')
    page.click('[data-snowdrop=member-row]')
    page.wait_for('[...document.querySelectorAll("[role=dialog] button")].some((b) => b.textContent.trim() === "Block")')
    page.expect(
        f'getComputedStyle([...document.querySelectorAll("[role=dialog] button")].find((b) => b.textContent.trim() === "Block")).color === {colour_of("var(--snowdrop-danger)")}',
        'Block is not red',
    )
