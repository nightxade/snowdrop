from common import COMPOSER, click_text, click_text_starting, forget_expected_errors, open_conversation, open_theme_picker, quiet
from harness import journey

WELCOME = '[data-snowdrop=welcome]'
# What the stored settings say about the chosen connection (null until one is chosen).
NOTHING_CHOSEN = '/"backend":null/.test(localStorage.getItem("snowdrop.settings") || "")'

NOT_BACK_IN_THE_DEMO = f'!!document.querySelector({WELCOME!r}) || !!document.querySelector("[role=dialog] [role=alert]")'


def open_settings_page(page, name):
    page.key(',', ['ctrl'])
    page.wait_for('!!document.querySelector("[role=dialog] nav")')
    click_text(page, '[role=dialog] nav button', name)
    quiet(page)


def leave_demo(page):
    """Settings > Connection > Leave demo: back to the Welcome screen."""
    open_settings_page(page, 'Connection')
    click_text(page, 'button', 'Leave demo…')
    page.wait_for('/Leave the demo/.test(document.body.textContent)')
    click_text(page, '[role=dialog] button', 'Leave demo')
    page.wait_for(f'!!document.querySelector({WELCOME!r})', 20000)


@journey()
def back_while_checking_the_daemon_does_not_connect(page):
    """Welcome > Connect to signal-cli > Connect starts checking the daemon; Back before it answers. The user went back, so
    nothing is chosen when the answer arrives: the Welcome screen stays and no connection is saved."""
    leave_demo(page)
    # A daemon that answers after a moment.
    page.eval(
        'const _ = 0; window.__asked = 0; window.__answered = 0;'
        ' window.fetch = (u, o) => { window.__asked++; return new Promise((r) => setTimeout(() => {'
        ' let body = "{}"; try { body = JSON.stringify({ jsonrpc: "2.0", id: JSON.parse(o.body).id, result: [] }); } catch (e) { /* the health check */ }'
        ' window.__answered++; r(new Response(body, { status: 200, headers: { "content-type": "application/json" } })); }, 1200)); }; return 1'
    )
    click_text_starting(page, 'button', 'Connect to signal-cli')
    page.wait_for('!!document.querySelector("input")')
    page.key('Enter')
    page.wait_for('/Checking/.test(document.body.textContent)')
    click_text(page, 'button', 'Back')
    # The daemon's answer arrives after Back, and the app would act on it in the moments after: watch those.
    page.wait_for('window.__asked > 0 && window.__answered === window.__asked', 6000)
    page.expect_stays(NOTHING_CHOSEN, 800)


@journey()
def leaving_the_demo_forgets_its_drafts(page):
    """A draft typed in a demo chat is stored with the demo's local state; Leave demo clears it, as a real sign-out does,
    while the settings stay."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type_fast('an unsent thought')
    page.wait_for('/an unsent thought/.test(localStorage.getItem("snowdrop.local:demo") || "")')
    leave_demo(page)
    assert page.eval('localStorage.getItem("snowdrop.local:demo")') is None, 'the demo\'s drafts were kept'
    assert page.eval('!!localStorage.getItem("snowdrop.settings")'), 'the settings were lost'


@journey()
def leaving_the_demo_with_storage_full_says_so(page):
    """Storage refuses every write (full, or blocked) when the user confirms Leave demo. The choice to leave cannot be
    saved, so the reload would put them straight back in the demo: it must not happen silently (V13: a failed
    sign-out shows its error and stays signed in): the dialog stays up with an error, and the demo is not reopened silently."""
    page.eval(
        'const orig = Storage.prototype.setItem;'
        ' Storage.prototype.setItem = function (k, v) { if (k.startsWith("snowdrop.")) throw new DOMException("full", "QuotaExceededError"); return orig.call(this, k, v); };'
        ' window.__beforeLeave = 1; return 1'
    )
    open_settings_page(page, 'Connection')
    click_text(page, 'button', 'Leave demo…')
    page.wait_for('/Leave the demo/.test(document.body.textContent)')
    click_text(page, '[role=dialog] button', 'Leave demo')
    # Either the Welcome screen (the choice was kept), or the dialog still up with an error (it was not, and says so).
    page.wait_for(f'!!document.querySelector({WELCOME!r}) || !!document.querySelector("[role=dialog] [role=alert]") || (window.__beforeLeave === undefined && !!document.querySelector("[data-snowdrop=conversation-row]"))', 20000)
    forget_expected_errors(page)  # the app logs the failed restore on purpose
    page.expect(NOT_BACK_IN_THE_DEMO, 'Leave demo reloaded straight back into the demo, with no error')


@journey()
def a_setting_that_cannot_be_saved_says_so_once(page):
    """Storage refuses every write (full, or blocked) while the user changes the theme twice. The change still takes effect for
    the session, and the user is told once that it is not being saved, not on every write."""
    page.eval(
        'const orig = Storage.prototype.setItem;'
        ' Storage.prototype.setItem = function (k, v) { if (k.startsWith("snowdrop.")) throw new DOMException("full", "QuotaExceededError"); return orig.call(this, k, v); };'
        ' return 1'
    )
    open_settings_page(page, 'Appearance')
    open_theme_picker(page)
    page.wait_for('!!document.querySelector("[data-theme-card=linen]")')
    page.click('[data-theme-card=linen]')
    page.wait_for('document.documentElement.getAttribute("data-theme") === "linen"')
    page.click('[data-theme-card=dusk]')
    page.wait_for('document.documentElement.getAttribute("data-theme") === "dusk"')
    page.wait_for('/Couldn.t save your changes/.test(document.body.textContent)')
    page.expect('(document.body.textContent.match(/Couldn.t save your changes/g) || []).length === 1', 'the failed save was reported more than once')
