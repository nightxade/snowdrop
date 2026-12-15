"""Settings usability guard (DECISIONS H18b): a control that moves while you use it, or loses focus, is a bad control.

Every interactive control on every Settings page is used the way a person would, with the keyboard and with the
pointer, and each must stay where it was (within a couple of px) and keep focus. A slider that rescales the page under
its own thumb is exactly what this catches. The only exemptions are in `EXEMPT`, each with its reason.
"""
import os

from common import click_text, quiet, settle
from harness import journey

TOLERANCE = 2  # px, per edge of the box

# (page title, control label) -> why using it may move it. One list: nothing is exempt without a reason written here.
EXEMPT = {
    ('Appearance', 'Zoom'): 'rescales the whole window by design. It is a dropdown (a pick, not a drag that runs away from the pointer), so moving is only the page being zoomed; it must still keep focus',
    ('Appearance', 'Font size'): 'rescales the whole window by design; a dropdown for the same reason as Zoom, and it must still keep focus',
    ('Appearance', 'Standard'): 'the Layout choice (Standard or TUI) restyles every region of the window by design, the settings dialog included; it must still keep focus',
    ('Appearance', 'TUI'): 'the other half of the Layout choice above',
}
# The exempt controls that must be dropdowns rather than sliders.
EXEMPT_DROPDOWNS = (('Appearance', 'Zoom'), ('Appearance', 'Font size'))

# Controls whose value is changed by using them; they are driven. Buttons and links are not (activating one opens a
# dialog, runs an action or changes page): they are hovered and focused, which must not move them either.
VALUE_KINDS = {'switch', 'radio', 'select', 'range', 'text'}

# Kinds that are only hovered and focused, never activated, each with its reason (the one place such a kind is excused).
LOOK_ONLY = {
    'file': 'activating it opens the native file chooser, which the page cannot drive or dismiss',
    'color': 'activating it opens the native colour chooser, which the page cannot drive or dismiss',
    'disabled': 'a disabled control cannot be used or focused, so there is nothing to keep',
}

PAGE_NAMES = '[...document.querySelectorAll("[role=dialog] nav ul button")].map((b) => b.textContent.trim())'

# The page's interactive elements in order, each tagged `data-guard-index` and described: what it is and its label.
CONTROLS = """(() => {
  const root = document.querySelector('[data-settings-page]');
  if (!root) return [];
  const shown = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; };
  const found = [...root.querySelectorAll('button, input, select, textarea, a[href], [role=switch], [role=radio], [contenteditable=true]')];
  const out = [];
  for (const e of new Set(found)) {
    if (!shown(e) && e.type !== 'radio' && e.type !== 'file') continue;
    let kind = 'other';
    if (e.disabled) kind = 'disabled';
    else if (e.tagName === 'SELECT') kind = 'select';
    else if (e.tagName === 'TEXTAREA' || e.isContentEditable) kind = 'text';
    else if (e.tagName === 'INPUT') {
      if (e.type === 'range') kind = 'range';
      else if (e.type === 'radio') kind = 'radio';
      else if (e.type === 'checkbox') kind = 'switch';
      else if (['text', 'search', 'number', 'url', 'email', 'password', 'tel'].includes(e.type)) kind = 'text';
      else kind = e.type;
    } else if (e.getAttribute('role') === 'switch') kind = 'switch';
    else if (e.getAttribute('role') === 'radio') kind = 'radio';
    else if (e.tagName === 'BUTTON') kind = 'button';
    else if (e.tagName === 'A') kind = 'link';
    const named = e.getAttribute('aria-label') || (e.id && document.querySelector('label[for="' + CSS.escape(e.id) + '"]')?.textContent) || e.textContent || e.getAttribute('name') || e.type || '';
    e.setAttribute('data-guard-index', String(out.length));
    out.push({ index: out.length, kind, label: named.trim().replace(/\\s+/g, ' ').slice(0, 60) });
  }
  return out;
})()"""

SELECTOR = '[data-guard-index="%d"]'
# What the user sees and aims at: a radio's own box, or the group it belongs to (arrows move between its buttons).
TARGET = """(index) => {
  const e = document.querySelector('[data-guard-index="' + index + '"]');
  if (!e) return null;
  if (e.matches('[role=radio], input[type=radio]')) return e.closest('[role=radiogroup]') || e.parentElement;
  // A text field's visible box is its frame (the input narrows inside it when a clear button appears, which is not a move).
  if (e.tagName === 'INPUT') return e.closest('[class*="_field_"]') || e;
  return e;
}"""


def box(page, index):
    return page.eval(
        f'(() => {{ const t = ({TARGET})({index}); if (!t) return null; t.scrollIntoView({{ block: "center" }}); const r = t.getBoundingClientRect();'
        # Where the control sits in its scrolled page, so content shrinking under a scrolled page is not a move of the control.
        ' let s = t.parentElement; while (s && !(s.scrollHeight > s.clientHeight && /auto|scroll/.test(getComputedStyle(s).overflowY))) s = s.parentElement;'
        ' return { x: r.x, y: r.y + (s ? s.scrollTop : 0), w: r.width, h: r.height }; })()'
    )


def moved(a, b):
    if a is None or b is None:
        return 9999  # the control is gone: it moved as far as it can
    return max(abs(a[k] - b[k]) for k in ('x', 'y', 'w', 'h'))


def focus_is_inside(page, index):
    """Whether keyboard focus is still on the control (a radio: in its group, where the arrows move it)."""
    return page.eval(f'(() => {{ const t = ({TARGET})({index}); return !!t && t.contains(document.activeElement); }})()')


def alive(page, index):
    return page.eval(f'!!document.querySelector({SELECTOR % index!r})')


def focus(page, index):
    page.eval(f'(() => {{ document.querySelector({SELECTOR % index!r})?.focus(); return 1; }})()')


def pick(page, index):
    """Marks what a pointer would aim at (a hidden radio input: its label) and returns its selector."""
    page.eval(
        f'(() => {{ for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
        f' const e = document.querySelector({SELECTOR % index!r}); if (!e) throw new Error("the control is gone");'
        ' const t = e.matches("input") && e.getBoundingClientRect().width < 4 ? (e.closest("label") || e.parentElement) : e;'
        ' t.scrollIntoView({ block: "center" }); t.setAttribute("data-journey-pick", ""); return 1; })()'
    )
    return '[data-journey-pick]'


def verify(problems, where, how, page, index, before, allow_move):
    d = moved(before, box(page, index))
    if d > TOLERANCE and not allow_move:
        problems.append(f'{where}: moved {d:.1f} px by {how}')
    if not focus_is_inside(page, index):
        problems.append(f'{where}: lost focus by {how}')


def drive(page, title, c, problems):
    """Uses one control with the keyboard, then the pointer; records what moved or lost focus. Returns what was done."""
    index, kind, label = c['index'], c['kind'], c['label']
    where = f'{title} > {label or kind} ({kind})'
    allow_move = (title, label) in EXEMPT
    if kind == 'disabled':
        return 'skipped'
    if kind in ('button', 'link') or kind in LOOK_ONLY:
        before = box(page, index)
        page.hover(pick(page, index))
        settle(page, 100)
        if moved(before, box(page, index)) > TOLERANCE:
            problems.append(f'{where}: moved when hovered')
        focus(page, index)
        settle(page, 100)
        if moved(before, box(page, index)) > TOLERANCE:
            problems.append(f'{where}: moved when focused')
        return 'looked'
    if kind not in VALUE_KINDS:
        problems.append(f'{where}: the guard cannot use a control of kind {kind!r}: teach it, or exempt it with a reason')
        return 'unknown'

    # --- keyboard
    focus(page, index)
    before = box(page, index)
    original = page.eval(f'document.querySelector({SELECTOR % index!r})?.value ?? ""')
    checked_at = page.eval(
        f'(() => {{ const me = document.querySelector({SELECTOR % index!r}); const g = me && (me.closest("[role=radiogroup]") || me.parentElement);'
        ' const radios = g ? [...g.querySelectorAll("[role=radio], input[type=radio]")] : [];'
        ' return radios.findIndex((r) => r.checked || r.getAttribute("aria-checked") === "true"); })()'
    )
    if kind == 'switch':
        page.key(' ')
        settle(page, 200)
        verify(problems, where, 'Space', page, index, before, allow_move)
        page.key(' ')
    elif kind == 'radio':
        page.key('ArrowRight')
        settle(page, 200)
        verify(problems, where, 'an arrow key', page, index, before, allow_move)
        page.key('ArrowLeft')
    elif kind == 'select':
        page.key('ArrowDown')
        settle(page, 250)
        verify(problems, where, 'ArrowDown', page, index, before, allow_move)
        page.key('ArrowUp')
    elif kind == 'range':
        page.key('ArrowRight')
        settle(page, 200)
        verify(problems, where, 'ArrowRight', page, index, before, allow_move)
        page.key('ArrowLeft')
    elif kind == 'text':
        page.key('End')
        page.type('0')  # a character every text field accepts (a hex field refuses letters)
        settle(page, 200)
        verify(problems, where, 'typing', page, index, before, allow_move)
        page.key('BackSpace')  # GDK's key name
        settle(page, 150)
        mismatch = f'(document.querySelector({SELECTOR % index!r})?.value ?? "") !== {original!r}'
        if page.eval(mismatch) and original:
            # A field that refused the typed character (a length limit) lost one of its own on Backspace: type the original back.
            page.key('a', ['ctrl'])
            page.type(original)
            settle(page, 150)
        if page.eval(mismatch):
            problems.append(f'{where}: the guard could not restore the typed text (state would leak into later controls)')
    settle(page, 200)
    if not alive(page, index):
        # Already reported above (the element was replaced, so it lost its place and focus). Tag again so the pointer run can go on.
        page.eval(CONTROLS)
        if not alive(page, index):
            return 'gone'

    # --- pointer
    before = box(page, index)
    page.click(pick(page, index))
    settle(page, 250)
    verify(problems, where, 'a click', page, index, before, allow_move)
    if not alive(page, index):
        page.eval(CONTROLS)
        if not alive(page, index):
            return 'gone'
    if kind == 'select':
        # The native list may be open: a click on the page's own heading closes it (Escape could close Settings).
        page.click('[data-settings-page] [data-page-heading]')
        settle(page, 200)
    if kind == 'switch':
        page.click(pick(page, index))  # switched back
        settle(page, 150)
    if kind == 'radio':
        # Put the group back to the choice it had, so the state does not leak into the controls after it.
        page.eval(
            f'(() => {{ for (const e of document.querySelectorAll("[data-journey-pick]")) e.removeAttribute("data-journey-pick");'
            f' const me = document.querySelector({SELECTOR % index!r}); if (!me) return 0;'
            ' const group = (me.closest("[role=radiogroup]") || me.parentElement);'
            ' const radios = [...group.querySelectorAll("[role=radio], input[type=radio]")];'
            f' const want = radios[{checked_at}]; if (!want) return 0;'
            ' const t = want.matches("input") && want.getBoundingClientRect().width < 4 ? (want.closest("label") || want.parentElement) : want;'
            ' t.setAttribute("data-journey-pick", ""); return 1; })()'
        )
        page.click('[data-journey-pick]')
        settle(page, 150)
    return 'used'


@journey(slow=True)
def no_settings_control_moves_or_loses_focus_when_used(page):
    """Every control on every Settings page, used by keyboard and by pointer, stays put (within 2 px) and keeps focus; Zoom and Font size rescale the window by design (named exemptions) and must still be dropdowns."""
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    names = page.eval(PAGE_NAMES)
    assert len(names) >= 10, f'too few settings pages to guard: {names}'
    only = os.environ.get('SNOWDROP_GUARD_PAGES')  # a comma list of page names, to work on one page; unset runs all
    if only:
        names = [n for n in names if n in only.split(',')]
    problems = []
    tally = {}
    for name in names:
        click_text(page, '[role=dialog] nav ul button', name)
        quiet(page)
        page.wait_for('!!document.querySelector("[data-settings-page]")')
        count = len(page.eval(CONTROLS))
        for i in range(count):
            # Tagged afresh before each control: each is judged on its own, whatever an earlier one re-rendered.
            controls = page.eval(CONTROLS)
            if i >= len(controls):
                problems.append(f'{name}: the page lost controls after using the ones before #{i}')
                break
            c = controls[i]
            result = drive(page, name, c, problems)
            tally[result] = tally.get(result, 0) + 1
            quiet(page, 2)
            if not page.eval('!!document.querySelector("[role=dialog] nav")'):
                raise AssertionError(f'Settings closed while using {name} > {c["label"]!r} ({c["kind"]}); controls so far: {tally}')
    assert only or tally.get('used', 0) >= 25, f'only {tally} controls were used: the guard hardly ran'
    assert not problems, 'controls that moved or lost focus:\n  ' + '\n  '.join(problems)
    # The exempt ones are dropdowns, never sliders.
    for title, label in EXEMPT_DROPDOWNS:
        click_text(page, '[role=dialog] nav ul button', title)
        quiet(page)
        kind = page.eval(
            '(() => { const l = [...document.querySelectorAll("[data-settings-page] label")].find((x) => x.textContent.trim() === '
            + repr(label)
            + '); const c = l && document.getElementById(l.htmlFor); return c ? c.tagName.toLowerCase() : null; })()'
        )
        assert kind == 'select', f'{title} > {label} is a {kind}, not a dropdown'
