"""The config tier (DECISIONS H17): files in the config folder that other tools edit, and the open app follows.

The page runs with `journeyConfig=<journey name>`: its config folder is a temp directory the journey build's server
shares (devserver/journeyConfig.ts), never the user's real one. The journey edits the files the way a dotfiles tool
does (write aside, rename over), and the open app must repaint.
"""
import json
import os
from pathlib import Path

from common import click_text, open_theme_picker, quiet, settle
from harness import journey

SHOTS = Path(__file__).parent / 'shots'
ACCENT = 'getComputedStyle(document.documentElement).getPropertyValue("--snowdrop-accent").trim().toLowerCase()'
CHAT_BG = 'getComputedStyle(document.documentElement).getPropertyValue("--snowdrop-bg-chat").trim().toLowerCase()'
NOTICE = 'document.body.textContent.includes("config.json")'


def config_dir(name):
    base = os.environ.get('SNOWDROP_JOURNEY_CONFIG_DIR')
    assert base, 'run through `npm run journeys`: it makes the temp config folder the page reads'
    return Path(base) / name


def outside_write(name, rel, text):
    """What a dotfiles tool does: write the new file aside, then rename it over."""
    target = config_dir(name) / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    temp = target.with_name(target.name + '.tool-tmp')
    temp.write_text(text)
    os.replace(temp, target)


def read_config(name):
    return json.loads((config_dir(name) / 'config.json').read_text())


def config_json_has(name, check):
    try:
        return bool(check(read_config(name)))
    except (OSError, ValueError, KeyError):
        return False


def wait_until(page, name, check, message):
    # Polls from the runner's side: the app writes after its own debounce.
    for _ in range(80):
        if config_json_has(name, check):
            return
        settle(page, 100)
    raise AssertionError(message)


@journey(query='journeyConfig=config_json_accent_write_repaints_the_open_app')
def config_json_accent_write_repaints_the_open_app(page):
    """An outside tool writes an accent into config.json while Snowdrop is open: the accent repaints, with no restart, and the window does not write the file back over it."""
    name = 'config_json_accent_write_repaints_the_open_app'
    wait_until(page, name, lambda c: 'appearance' in c, 'the first run did not write config.json')
    before = page.eval(ACCENT)
    outside_write(name, 'config.json', json.dumps({'version': 1, 'appearance': {'accent': '#ff0066'}}))
    page.wait_for(f'{ACCENT} === "#ff0066"')
    assert before != '#ff0066'
    quiet(page)
    SHOTS.mkdir(exist_ok=True)
    page.shot(SHOTS / 'config-tier-accent-repaint.png')
    settle(page, 600)
    assert read_config(name)['appearance']['accent'] == '#ff0066', 'the window overwrote the outside edit'


@journey(query='journeyConfig=wallbash_theme_file_repaints_while_selected')
def wallbash_theme_file_repaints_while_selected(page):
    """config.json selects the theme file themes/wallbash.json by id; rewriting that file repaints the open app live, and deleting it falls back to Dusk with a notice."""
    name = 'wallbash_theme_file_repaints_while_selected'

    def theme(bg):
        return json.dumps({'id': 'wallbash', 'name': 'Wallbash', 'kind': 'dark', 'tokens': {'bg-chat': bg, 'accent': '#33aa66'}})

    # Every value data-theme takes from here on, so a flash of Dusk cannot hide between two polls.
    page.eval(
        '(window.__themesSeen = [document.documentElement.getAttribute("data-theme")],'
        ' new MutationObserver(() => window.__themesSeen.push(document.documentElement.getAttribute("data-theme")))'
        '.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] }), true)'
    )
    outside_write(name, 'themes/wallbash.json', theme('#112233'))
    outside_write(name, 'config.json', json.dumps({'version': 1, 'appearance': {'themeId': 'wallbash'}}))
    page.wait_for('document.documentElement.getAttribute("data-theme") === "wallbash"')
    page.wait_for(f'{CHAT_BG} === "#112233"')
    # A plain rewrite, then what HyDE's `mv` across filesystems does (an empty file, half of it, the whole).
    outside_write(name, 'themes/wallbash.json', theme('#223311'))
    page.wait_for(f'{CHAT_BG} === "#223311"')
    target = config_dir(name) / 'themes' / 'wallbash.json'
    whole = theme('#334455')
    for partial in ('', whole[:25]):
        target.write_text(partial)
        settle(page, 250)
    target.write_text(whole)
    page.wait_for(f'{CHAT_BG} === "#334455"')
    # Past the settling time, so a late notice would be on screen.
    settle(page, 1200)
    quiet(page)
    assert page.eval('document.documentElement.getAttribute("data-theme")') == 'wallbash'
    assert not page.eval('document.body.textContent.includes("Using Dusk")'), 'a rewrite showed the missing-theme notice'
    assert not page.eval('document.body.textContent.includes("themes/wallbash.json")'), 'a write in progress showed a bad-file notice'
    seen = page.eval('window.__themesSeen')
    # From the switch to Wallbash on: before it, the theme file alone may be read first, and Dusk applied again.
    assert all(t == 'wallbash' for t in seen[seen.index('wallbash'):]), f'data-theme left wallbash: {seen}'
    SHOTS.mkdir(exist_ok=True)
    page.shot(SHOTS / 'config-tier-wallbash-repaint.png')
    os.remove(config_dir(name) / 'themes' / 'wallbash.json')
    page.wait_for('document.documentElement.getAttribute("data-theme") === "dusk"')
    page.wait_for('document.body.textContent.includes("Using Dusk")')


@journey(query='journeyConfig=broken_config_file_shows_a_notice_and_keeps_the_look')
def broken_config_file_shows_a_notice_and_keeps_the_look(page):
    """A config.json that stops being valid shows a notice naming the file and leaves the look as it was; when it is fixed, the new values apply."""
    name = 'broken_config_file_shows_a_notice_and_keeps_the_look'
    outside_write(name, 'config.json', json.dumps({'version': 1, 'appearance': {'accent': '#ff0066'}}))
    page.wait_for(f'{ACCENT} === "#ff0066"')
    outside_write(name, 'config.json', '{ "appearance": { "accent": ')
    page.wait_for(NOTICE)
    quiet(page)
    assert page.eval(ACCENT) == '#ff0066', 'a broken file changed the look'
    outside_write(name, 'config.json', json.dumps({'version': 1, 'appearance': {'accent': '#0066ff'}}))
    page.wait_for(f'{ACCENT} === "#0066ff"')


@journey(query='journeyConfig=settings_change_lands_in_config_json')
def settings_change_lands_in_config_json(page):
    """Choosing a theme in Settings > Appearance writes it to config.json (and only the config tier's keys: nothing private)."""
    name = 'settings_change_lands_in_config_json'
    wait_until(page, name, lambda c: 'appearance' in c, 'the first run did not write config.json')
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog]")')
    click_text(page, '[role=dialog] button', 'Appearance')
    open_theme_picker(page)
    page.wait_for('!!document.querySelector("[data-theme-card=nord]")')
    settle(page, 200)
    page.eval('(document.querySelector("[data-theme-card=nord]").scrollIntoView({ block: "center" }), true)')
    settle(page, 100)
    page.click('[data-theme-card="nord"]')
    page.wait_for('document.documentElement.getAttribute("data-theme") === "nord"')
    wait_until(page, name, lambda c: c['appearance']['themeId'] == 'nord', 'the choice did not reach config.json')
    text = (config_dir(name) / 'config.json').read_text()
    assert 'connection' not in text and 'daemonUrl' not in text, 'a private key reached config.json'
