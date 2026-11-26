from common import COMPOSER, click_text, click_text_starting, open_conversation, quiet
from harness import journey

WELCOME = '[data-snowdrop=welcome]'
# What the stored settings say about the chosen connection (null until one is chosen).
NOTHING_CHOSEN = '/"backend":null/.test(localStorage.getItem("snowdrop.settings") || "")'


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
        'const slow = (window.fetch = (u, o) => new Promise((r) => setTimeout(() => {'
        ' let body = "{}"; try { body = JSON.stringify({ jsonrpc: "2.0", id: JSON.parse(o.body).id, result: [] }); } catch (e) { /* the health check */ }'
        ' r(new Response(body, { status: 200, headers: { "content-type": "application/json" } })); }, 1200))); return 1'
    )
    click_text_starting(page, 'button', 'Connect to signal-cli')
    page.wait_for('!!document.querySelector("input")')
    page.key('Enter')
    page.wait_for('/Checking/.test(document.body.textContent)')
    click_text(page, 'button', 'Back')
    page.expect_stays(NOTHING_CHOSEN, 3500)


@journey()
def leaving_the_demo_forgets_its_drafts(page):
    """A draft typed in a demo chat is stored with the demo's local state; Leave demo clears it, as a real sign-out does,
    while the settings stay."""
    open_conversation(page, 'dm-priya')
    page.click(COMPOSER)
    page.type('an unsent thought')
    page.wait_for('/an unsent thought/.test(localStorage.getItem("snowdrop.local:demo") || "")')
    leave_demo(page)
    assert page.eval('localStorage.getItem("snowdrop.local:demo")') is None, 'the demo\'s drafts were kept'
    assert page.eval('!!localStorage.getItem("snowdrop.settings")'), 'the settings were lost'
