"""
Drives the app in real WebKitGTK (the engine of the desktop build) for user
journeys: real GDK key, pointer and scroll events, in an offscreen window.

Needs only the system PyGObject (Gtk 3, WebKit2 4.1). Nothing here touches the
user's data: every journey gets a fresh page load in a webview with an ephemeral data manager.
"""
import functools
import gc
import json
import os
import re
import sys
import time
from pathlib import Path
from urllib.parse import urlsplit

# No GPU or compositor under an offscreen window: render in software, and use
# the X11 backend (XWayland on Wayland desktops), where synthetic input into
# an offscreen window is stable. Must be set before WebKit is imported. These
# are defaults: a value already in the environment wins.
os.environ.setdefault('WEBKIT_DISABLE_COMPOSITING_MODE', '1')
os.environ.setdefault('WEBKIT_DISABLE_DMABUF_RENDERER', '1')
os.environ.setdefault('LIBGL_ALWAYS_SOFTWARE', '1')
os.environ.setdefault('GDK_BACKEND', 'x11')
# Cut off from the user's real desktop: nothing here is announced there, and nothing that ends there ends a run.
os.environ['NO_AT_BRIDGE'] = '1'
for bus in ('DBUS_SESSION_BUS_ADDRESS', 'AT_SPI_BUS_ADDRESS'):
    os.environ[bus] = 'unix:path=/nonexistent'

import gi  # noqa: E402

gi.require_version('Gdk', '3.0')
gi.require_version('Gtk', '3.0')
gi.require_version('WebKit2', '4.1')
from gi.repository import Gdk, GLib, Gtk, WebKit2  # noqa: E402



def require_display():
    """Stops with a clear message when there is no display to open a window on."""
    if Gdk.Display.get_default() is None:
        sys.exit(
            'The journeys need an X display (X11, or XWayland on a Wayland desktop): '
            'DISPLAY is not set or cannot be opened.'
        )


def _handle_event(event):
    """GTK's own handling, except that this process never hears that it lost the X selection. X has one for the whole
    screen, which the journeys run at once share (with the user's own programs, on a desktop): WebKit collapses the
    page's selection when another window takes it, so a journey that selects text would undo another's Ctrl+A."""
    if event.type == Gdk.EventType.SELECTION_CLEAR and event.selection.selection.name() == 'PRIMARY':
        return
    Gtk.main_do_event(event)


Gdk.event_handler_set(_handle_event)

MAIN_CTX = GLib.MainContext.default()

# Reported by browsers for harmless layout feedback loops.
IGNORED_PAGE_ERRORS = ('ResizeObserver loop',)

# The window, in window px. The page is scaled by 0.9 at the default Zoom of 100% (DECISIONS H18b), so this window is
# laid out 1280 x 800 layout px, the size the journeys' measurements and breakpoints were written for.
WIDTH, HEIGHT = 1152, 720
POLL_S = 0.025


def one_line(js, limit=240):
    """One short line of a script, for failure messages."""
    one = ' '.join(js.split())
    return one if len(one) <= limit else one[: limit - 1] + '…'


class JourneyFailure(Exception):
    """A journey failed: an expectation, or the harness or page itself."""


class ExpectationFailed(JourneyFailure):
    """The page was fine, and what the journey expected did not happen (in time)."""


class ScriptThrew(JourneyFailure):
    """A script the journey ran threw."""


# Where a journey's time went, for `--timing`: seconds in fixed pauses (`pump`), in the polling pause of
# `wait_for` / `expect_stays`, and in scripts run in the page (`_run`).
SPENT = {'pause': 0.0, 'poll': 0.0, 'script': 0.0}


def pump(ms, kind='pause'):
    """Run the GTK main loop for `ms` (the multi-process WebKit needs it)."""
    SPENT[kind] += ms / 1000.0
    end = time.monotonic() + ms / 1000.0
    while time.monotonic() < end:
        if MAIN_CTX.pending():
            MAIN_CTX.iteration(False)
        else:
            time.sleep(0.004)


def pump_until(predicate, timeout_ms):
    end = time.monotonic() + timeout_ms / 1000.0
    while time.monotonic() < end:
        if predicate():
            return True
        if MAIN_CTX.pending():
            MAIN_CTX.iteration(False)
        else:
            time.sleep(0.004)
    return predicate()


# ---------------------------------------------------------------- registry

JOURNEYS = []


def journey(query='', known_bug=None, fails_at=None, settings=None, notifications=False, microphone=None, slow=False, motion=False, backend='mock', receive='on-connection', open_page=None, linked=True, onscreen=False):
    """Registers a journey: `def name(page)`. `query` is added to the app's URL
    (for example `journeyCatchUp=held`, a demo that acts like a patched signal-cli).

    `settings` is merged over the stored settings the journey starts with (a mode such as
    `{'appearance': {'shell': 'tui'}}`, or `{'plugins': {'vim-mode': {'enabled': True}}}`): the
    state a user would have chosen before this session. `notifications=True` gives the page a
    granted `Notification` that only records what the app shows (`page.notifications()`), since
    a real desktop notification cannot be observed from here.

    `known_bug` marks a journey that describes behaviour the app does not have
    yet. It must also say where it is expected to fail: `fails_at` is text of
    the journey line (such as `page.expect_stays(is_current(0)`) whose
    expectation does not hold. The journey counts as a known bug only when it
    fails there, by an expectation (never a script error, a missing element, a
    page error or a timeout elsewhere); any other failure fails the run. The run
    also fails when the journey starts passing, so the marker goes with the fix.

    `slow=True` puts the journey in the full tier: `npm run journeys` (the commit gate) skips it and
    `npm run journeys -- --full` runs it. Only for a journey that is very slow and whose rule is also
    pinned elsewhere; naming a journey on the command line runs it whatever its tier.

    Journeys run with the app's own "Reduce motion" setting on (`BASE_SETTINGS`), so animations and
    smooth scrolling cost no waiting. `motion=True` runs the journey with it off, as most users have it:
    for the journeys about scrolling, jumps and anything that animates.

    `backend='daemon'` is the daemon tier (journeys/daemon_world.py): the journey is `def name(page, world)`, and the
    web build runs with `connection.backend = 'signal-cli'` against the real snowdrop-daemon, which talks to a fake
    Signal; `world` drives the cast (`world.contact('Ada').says('hi')`). Such a journey runs only with
    `run.py --backend daemon`, never in the default tier. There is no `window.__journey` (it belongs to the mock),
    and the page's clock is the real one. `receive` is the daemon's `--receive-mode`. A daemon journey starts with
    the page closed and opens it with `page.open()` itself (`open_page=True` has the runner do it first): the app
    reads its contacts when it connects and does not see one the account accepts later, so the cast comes first.
    `linked=False` starts the daemon with no account: the journey links it, with `world.phone()` as the phone that
    scans the code (`world.approve_link(page)`).

    `onscreen=True` runs the journey in a normal window, on a display of its own that nobody sees (run.py,
    `broadway`): WebKit loads no video in an offscreen window. Only for journeys that need it.
    """
    if callable(query):
        raise TypeError('write @journey() with parentheses: a bare @journey registers nothing')
    if backend not in ('mock', 'daemon'):
        raise ValueError(f'unknown backend {backend!r}: mock or daemon')
    if open_page is None:
        open_page = backend == 'mock'
    if known_bug is not None and not fails_at:
        raise ValueError('a known_bug journey must say where it fails (fails_at=...)')

    if motion:
        settings = _merged(settings or {}, {'appearance': {'reducedMotion': 'off'}})

    def register(fn):
        JOURNEYS.append(
            {
                'name': fn.__name__,
                'fn': fn,
                'query': query,
                'doc': (fn.__doc__ or '').strip(),
                'known_bug': known_bug,
                'fails_at': fails_at,
                'settings': settings,
                'notifications': notifications,
                'microphone': microphone,
                'slow': slow,
                'backend': backend,
                'receive': receive,
                'open_page': open_page,
                'linked': linked,
                'onscreen': onscreen,
            }
        )
        return fn

    return register


# ---------------------------------------------------------------- page setup

# What the desktop app does (tauri.conf.json `freezePrototype`), and the
# settings that make the demo open straight into the app, quiet and themed.
# `__SETTINGS__` is the stored settings object (JSON), `__NOTIFICATIONS__` and `__MIC_DENIED__` true or false.
PRELOAD_JS = r"""
// What this page started with, before anything of ours or the app's touches storage: the runner checks that
// it is nothing (see Page.open), since the webview is reused between journeys.
window.__started = { local: null, session: null, cookie: null, idb: null, navigation: null };
(function () {
  var s = window.__started;
  try { s.local = Object.keys(localStorage); } catch (e) { s.local = 'unreadable: ' + e; }
  try { s.session = Object.keys(sessionStorage); } catch (e) { s.session = 'unreadable: ' + e; }
  try { s.cookie = document.cookie; } catch (e) { s.cookie = 'unreadable: ' + e; }
  try { s.navigation = performance.getEntriesByType('navigation')[0].type; } catch (e) { s.navigation = 'unreadable: ' + e; }
  try { indexedDB.databases().then(function (dbs) { s.idb = dbs.map(function (d) { return d.name; }); }, function (e) { s.idb = 'unreadable: ' + e; }); } catch (e) { s.idb = 'unreadable: ' + e; }
})();
(function () {
  // A fixed clock: the demo world is built from the current time, so without this the chats hold
  // different messages at different hours and dates. Every run starts at the same local moment
  // (Wednesday 10 June 2026, 15:00) and time then runs normally, across reloads too. Not in the daemon tier:
  // the daemon and the fake Signal stamp messages with the real time, which the page must agree with.
  if (__DAEMON__) return;
  var Real = Date;
  var offset;
  try { offset = Number(sessionStorage.getItem('__journey_clock')); } catch (e) { offset = 0; }
  if (!offset) {
    offset = new Real(2026, 5, 10, 15, 0, 0).getTime() - Real.now();
    try { sessionStorage.setItem('__journey_clock', String(offset)); } catch (e) { /* per page then */ }
  }
  class JourneyDate extends Real {
    constructor(...args) {
      if (args.length === 0) super(Real.now() + offset);
      else super(...args);
    }
    static now() { return Real.now() + offset; }
  }
  window.Date = JourneyDate;
})();
Object.freeze(Object.prototype);
// Input the page has received (see Page._input_barrier): a step returns once its own events arrived. The
// count is posted to the runner as each event comes in (the first listener on the window, ahead of the app's).
window.__inputSeen = 0;
['keydown', 'keyup', 'pointerdown', 'pointerup'].forEach(function (type) {
  window.addEventListener(type, function () {
    window.__inputSeen++;
    try { window.webkit.messageHandlers.inputseen.postMessage(window.__inputSeen); } catch (e) { /* counted anyway */ }
  }, true);
});
// The last things that happened to input, focus and the selection, which the runner prints when a journey fails: a key or a
// click that did something else than usual on a slow machine cannot be seen in the screenshot.
window.__inputLog = [];
(function () {
  function name(e) {
    if (!e || !e.closest) return e === window ? 'window' : 'document';
    var marked = e.closest('[data-snowdrop]');
    return e.tagName.toLowerCase() + (e.getAttribute('role') ? '[' + e.getAttribute('role') + ']' : '') + (marked ? ' in ' + marked.getAttribute('data-snowdrop') : '') + (e.isConnected ? '' : ' (gone)');
  }
  function note(what, target) {
    var at = document.activeElement;
    var caret = at && typeof at.selectionStart === 'number' ? ' ' + at.selectionStart + '-' + at.selectionEnd + ' of ' + at.value.length : '';
    window.__inputLog.push(Math.round(performance.now()) + ' ' + what + ' ' + name(target) + ' | focus ' + name(at) + caret);
    if (window.__inputLog.length > 60) window.__inputLog.shift();
  }
  ['keydown', 'keyup', 'pointerdown', 'pointerup', 'click', 'focusin', 'focusout', 'input'].forEach(function (type) {
    window.addEventListener(type, function (e) {
      var key = e.key ? ' ' + (e.ctrlKey ? 'ctrl+' : '') + e.key : '';
      note(type + key + (e.clientX === undefined ? '' : ' ' + Math.round(e.clientX) + ',' + Math.round(e.clientY)), e.target);
    }, true);
  });
  document.addEventListener('selectionchange', function () { note('selectionchange', document.activeElement); }, true);
  ['focus', 'blur'].forEach(function (type) { window.addEventListener(type, function (e) { if (e.target === window) note('window ' + type, window); }); });
})();
// The app is up once the driver is installed (`window.__journey`) and the conversation list shows a row: the
// page tells the runner (with what it started with) instead of the runner polling for it. The daemon tier has
// no driver (it is the mock's), and a new account has no conversation yet: there the sidebar is what counts.
(function () {
  var driver, posted = false;
  function check() {
    if (posted) return;
    if (__DAEMON__ ? !document.querySelector('[data-snowdrop=sidebar]') : (!driver || !document.querySelector('[data-snowdrop=conversation-row]'))) return;
    posted = true;
    try { window.webkit.messageHandlers.pageready.postMessage(JSON.stringify(window.__started)); } catch (e) { /* the runner falls back to polling */ }
  }
  Object.defineProperty(window, '__journey', { configurable: true, get: function () { return driver; }, set: function (v) { driver = v; check(); } });
  new MutationObserver(function (_m, obs) { check(); if (posted) obs.disconnect(); }).observe(document, { childList: true, subtree: true });
})();
// The daemon tier, should the daemon lack a read the app makes on connect (it answers "not implemented yet"): name
// the method in `empty` with the answer to use instead, and it is listed in `window.__unimplemented` for the runner
// to report. Nothing is listed now: the daemon answers every read the app makes.
// Every RPC the daemon refuses is also listed in `window.__rpcErrors` (method, code, message), which the runner
// prints when a journey fails.
window.__unimplemented = [];
window.__rpcErrors = [];
if (__DAEMON__) (function () {
  var real = window.fetch;
  var empty = {};
  window.fetch = function (input, init) {
    var url = typeof input === 'string' ? input : String((input && input.url) || '');
    var request = null;
    try { request = url.indexOf('/api/v1/rpc') >= 0 && init && typeof init.body === 'string' ? JSON.parse(init.body) : null; } catch (e) { request = null; }
    var pending = real.apply(this, arguments);
    if (!request) return pending;
    return pending.then(function (res) {
      return res.clone().json().then(function (body) {
        // The link code the app shows as a QR code, for a journey in which a fake phone scans it (`__linkUri`).
        if (request.method === 'startLink' && body && body.result) window.__linkUri = body.result.deviceLinkUri;
        if (!(body && body.error)) return res;
        window.__rpcErrors.push([request.method, body.error.code, String(body.error.message), JSON.stringify(body.error.data || null).slice(0, 160)]);
        if (!(request.method in empty && String(body.error.message).indexOf('not implemented yet') === 0)) return res;
        if (window.__unimplemented.indexOf(request.method) < 0) window.__unimplemented.push(request.method);
        return new Response(JSON.stringify({ jsonrpc: '2.0', id: body.id, result: empty[request.method] }), { status: 200, headers: { 'Content-Type': 'application/json' } });
      }, function () { return res; });
    });
  };
})();
window.__errors = [];
window.addEventListener('error', function (e) { window.__errors.push(String(e.message)); });
window.addEventListener('unhandledrejection', function (e) { window.__errors.push('rejection: ' + String(e.reason)); });
(function () {
  var original = console.error;
  console.error = function () {
    try {
      window.__errors.push('console.error: ' + Array.prototype.map.call(arguments, function (a) {
        return a instanceof Error ? a.message : String(a);
      }).join(' '));
    } catch (e) { /* never break the page's own logging */ }
    return original.apply(console, arguments);
  };
})();
(function () {
  try {
    if (!sessionStorage.getItem('__journey_seeded')) {
      sessionStorage.setItem('__journey_seeded', '1');
      localStorage.setItem('snowdrop.settings', JSON.stringify({ v: __SETTINGS_VERSION__, data: __SETTINGS__ }));
    }
  } catch (e) { window.__errors.push('seed failed: ' + e); }
})();
if (__MIC_DENIED__) {
  // The user (or the system) said no to the microphone: what a denied permission prompt gives the page.
  var denied = function () { return Promise.reject(new DOMException('Permission denied', 'NotAllowedError')); };
  if (window.MediaDevices) Object.defineProperty(window.MediaDevices.prototype, 'getUserMedia', { value: denied, configurable: true, writable: true });
  else Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia: denied }, configurable: true });
}
if (__NOTIFICATIONS__) {
  // Records what the app shows. Granted, so the app takes the same path as with a real permission.
  window.__notified = [];
  window.__notifiedInstances = [];
  window.Notification = function (title, options) {
    var record = { title: String(title), body: String((options && options.body) || ''), tag: String((options && options.tag) || ''), closed: false };
    window.__notified.push(record);
    window.__notifiedInstances.push(this);
    this.close = function () { record.closed = true; };
  };
  window.Notification.permission = 'granted';
  window.Notification.requestPermission = function () { return Promise.resolve('granted'); };
}
"""

BASE_SETTINGS = {
    'appearance': {'themeId': 'dusk', 'reducedMotion': 'on'},
    'connection': {'backend': 'mock', 'mockLiveliness': False, 'daemonUrl': '/signal-cli', 'account': None},
}


def _merged(base, extra):
    out = dict(base)
    for key, value in (extra or {}).items():
        out[key] = _merged(out[key], value) if isinstance(out.get(key), dict) and isinstance(value, dict) else value
    return out


# The settings schema's current version, read from the app: seeded settings stored under an older one are
# migrated on load, and a migration can rewrite what a journey set (v5 rebuilt `fontSize` from the old
# `fontScale`, so a journey's font size was silently 15).
SETTINGS_VERSION = int(re.search(r"key: 'snowdrop\.settings',\s*version: (\d+)", (Path(__file__).resolve().parent.parent / 'src/core/stores/settings.ts').read_text()).group(1))


def preload_js(settings=None, notifications=False, microphone=None, daemon=False):
    """The script run in every page before the app: frozen prototype, error capture, seeded settings."""
    return (
        PRELOAD_JS.replace('__SETTINGS__', json.dumps(_merged(BASE_SETTINGS, settings))).replace('__SETTINGS_VERSION__', str(SETTINGS_VERSION))
        .replace('__DAEMON__', 'true' if daemon else 'false')
        .replace('__NOTIFICATIONS__', 'true' if notifications else 'false')
        .replace('__MIC_DENIED__', 'true' if microphone == 'denied' else 'false')
    )

# DOM-style key names (what the docs and the app say) -> GDK key names.
KEY_NAMES = {
    ' ': 'space',
    'Enter': 'Return',
    'ArrowUp': 'Up',
    'ArrowDown': 'Down',
    'ArrowLeft': 'Left',
    'ArrowRight': 'Right',
    'PageDown': 'Page_Down',
    'PageUp': 'Page_Up',
    'Shift': 'Shift_L',
    'Control': 'Control_L',
    'Ctrl': 'Control_L',
    'Alt': 'Alt_L',
}

MOD_BITS = {
    'shift': (Gdk.ModifierType.SHIFT_MASK, 'Shift_L'),
    'ctrl': (Gdk.ModifierType.CONTROL_MASK, 'Control_L'),
    'alt': (Gdk.ModifierType.MOD1_MASK, 'Alt_L'),
}
KEY_MOD_BITS = {
    'Shift_L': Gdk.ModifierType.SHIFT_MASK,
    'Control_L': Gdk.ModifierType.CONTROL_MASK,
    'Alt_L': Gdk.ModifierType.MOD1_MASK,
}


def _keyval(name):
    if len(name) == 1:
        kv = Gdk.unicode_to_keyval(ord(name))
    else:
        kv = Gdk.keyval_from_name(KEY_NAMES.get(name, name))
    if kv == 0:
        raise ValueError(f'unknown key: {name!r}')
    return kv


def _step(fn):
    """Marks a Page method as a journey step: a failure inside names it."""

    @functools.wraps(fn)
    def wrapper(self, *args, **kwargs):
        try:
            return fn(self, *args, **kwargs)
        except JourneyFailure:
            raise
        except Exception as e:  # a harness or script error, reported as the step's
            raise JourneyFailure(f'{fn.__name__}: {e}') from e

    return wrapper


# One web context (and so one web process and one memory cache) with an ephemeral data manager per
# runner process, reused by every journey that process runs. Each journey gets a fresh page load (the app
# is never reset in place) and, in the same webview and window as the journey before it (`_SHELL`: opening
# a webview costs ~0.15 s, a navigation inside one far less), unless that journey resized the window or the
# webview did not go blank in time. Everything the previous journey stored (local and session storage,
# IndexedDB, cookies) is cleared when it closes, and every page checks at its start that it found none
# (`Page._check_fresh`).
_CONTEXT = {}


def _shared_context():
    if 'context' not in _CONTEXT:
        manager = WebKit2.WebsiteDataManager.new_ephemeral()
        _CONTEXT['manager'] = manager
        _CONTEXT['context'] = WebKit2.WebContext.new_with_website_data_manager(manager)
    return _CONTEXT['context']


_TYPES = (WebKit2.WebsiteDataTypes.LOCAL_STORAGE | WebKit2.WebsiteDataTypes.SESSION_STORAGE
          | WebKit2.WebsiteDataTypes.INDEXEDDB_DATABASES | WebKit2.WebsiteDataTypes.COOKIES)


def _clear_website_data():
    manager = _CONTEXT.get('manager')
    if manager is None:
        return
    done = {}

    def cb(mgr, task, _data):
        try:
            mgr.clear_finish(task)
        except GLib.Error as e:
            done['error'] = str(e)
        done['done'] = True

    manager.clear(_TYPES, 0, None, cb, None)
    pump_until(lambda: 'done' in done, 5000)
    if 'done' not in done or 'error' in done:
        raise JourneyFailure(f'could not clear the website data between journeys: {done.get("error", "timed out")}')


_SHELL = {}


class Page:
    """One webview showing the app. Everything a journey does goes through here."""

    def __init__(self, base_url, query='', stored_settings=None, notifications=False, microphone=None, daemon=False):
        t_init = time.monotonic()
        self.phases = {}  # seconds spent opening the webview ('init'), loading ('load'), booting ('ready') and closing ('close')
        self.base_url = base_url
        self.query = query
        self.mods = Gdk.ModifierType(0)  # modifier keys currently held down
        self._seen_mark = 0  # the page's input count when the last step's barrier returned
        self._seen = 0  # the page's input count as last posted by the page
        self._resized = False
        display = Gdk.Display.get_default()
        seat = display.get_default_seat()
        self._keymap = Gdk.Keymap.get_for_display(display)
        self._keyboard = seat.get_keyboard()
        self._pointer = seat.get_pointer()

        self._page_ready = False  # the page said the app is up (`pageready`, see PRELOAD_JS)
        script = WebKit2.UserScript.new(
            preload_js(stored_settings, notifications, microphone, daemon),
            WebKit2.UserContentInjectedFrames.ALL_FRAMES,
            WebKit2.UserScriptInjectionTime.START,
            [f'{urlsplit(base_url).scheme}://{urlsplit(base_url).hostname}/*'],  # the app only, not the blank page between journeys
            None,
        )
        shell = _SHELL.get('shell')
        if shell is not None:
            shell['page'] = self
            shell['content'].remove_all_scripts()
            shell['content'].add_script(script)
            self.webview, self.window = shell['webview'], shell['window']
            self._shell = shell
            self.phases['init'] = time.monotonic() - t_init
            return

        context = _shared_context()
        settings = WebKit2.Settings()
        settings.set_property('hardware-acceleration-policy', WebKit2.HardwareAccelerationPolicy.NEVER)
        content = WebKit2.UserContentManager()
        content.add_script(script)
        shell = {'page': self, 'content': content}
        content.register_script_message_handler('inputseen')
        content.connect('script-message-received::inputseen', lambda m, msg: shell['page']._on_input_seen(m, msg))
        content.register_script_message_handler('pageready')
        content.connect('script-message-received::pageready', lambda m, msg: shell['page']._on_page_ready(m, msg))
        # As in the desktop app (wry's default): a video or a voice note may start by itself, with sound.
        policies = WebKit2.WebsitePolicies(autoplay=WebKit2.AutoplayPolicy.ALLOW)
        self.webview = WebKit2.WebView(web_context=context, user_content_manager=content, settings=settings, website_policies=policies)
        # Nothing in the runner has a microphone, camera or location to give: a permission prompt that reaches
        # here is answered "no". (In practice a microphone request in the offscreen window is never answered at all;
        # `microphone='denied'` gives the refusal instead.)
        self.webview.connect('permission-request', lambda _wv, request: request.deny() or True)
        self.webview.set_size_request(WIDTH, HEIGHT)
        if os.environ.get('JOURNEY_ONSCREEN'):
            # Broadway has no font resolution (-1), and WebKit scales the page by it.
            Gtk.Settings.get_default().set_property('gtk-xft-dpi', 96 * 1024)
            self.window = Gtk.Window()
        else:
            self.window = Gtk.OffscreenWindow()
        self.window.set_default_size(WIDTH, HEIGHT)
        self.window.add(self.webview)
        self.window.show_all()
        pump(25)
        shell.update(webview=self.webview, window=self.window)
        self._shell = shell
        self.phases['init'] = time.monotonic() - t_init

    # ------------------------------------------------------------ window

    @_step
    def resize(self, width, height):
        """Resizes the window (and so the page), as a user dragging its edge would."""
        self._resized = True
        self.webview.set_size_request(width, height)
        self.window.set_default_size(width, height)
        self.window.resize(width, height)
        pump(150)
        if not pump_until(lambda: self._run('return window.innerWidth;', 5000) == width, 3000):
            raise JourneyFailure(f'the window did not resize to {width} x {height}')
        pump(150)

    # ------------------------------------------------------------ lifecycle

    def open(self):
        done = {}
        t_open = time.monotonic()

        def on_load(_wv, event):
            if event == WebKit2.LoadEvent.FINISHED:
                done['ok'] = True

        load_handler = self.webview.connect('load-changed', on_load)
        url = self.base_url + (('?' + self.query) if self.query else '')
        self.webview.load_uri(url)
        # An offscreen window never becomes the active window, so the page
        # would never count as focused and WebKit drops keyboard input. Given while the page loads, so the
        # app boots focused, as in a window the user has just opened, and the pauses cost no time of their own.
        self.webview.grab_focus()
        pump(10)
        self.window_focus(True)
        loaded = pump_until(lambda: 'ok' in done, 20000)
        self.webview.disconnect(load_handler)
        if not loaded:
            raise JourneyFailure('the app did not finish loading')
        t_loaded = time.monotonic()
        self.phases['load'] = t_loaded - t_open
        # The page says when the app is up (no polling); if it never does, the same condition is polled for
        # the usual failure message.
        if not pump_until(lambda: self._page_ready, 20000):
            self.wait_for('!!window.__journey && !!document.querySelector("[data-snowdrop=conversation-row]")', 1000)
        self._check_fresh()
        self.phases['ready'] = time.monotonic() - t_loaded

    @_step
    def window_focus(self, focused):
        """Gives the window focus, or takes it away (the user switching to another app and back). It is
        the focus-change event GTK sends a real window, so the page sees what it sees there: `focus` and
        `blur` on `window`, and `document.hasFocus()` following."""
        ev = Gdk.Event.new(Gdk.EventType.FOCUS_CHANGE)
        ev.window = self.webview.get_window()
        ev.send_event = True
        ev.in_ = bool(focused)
        self.webview.emit('focus-in-event' if focused else 'focus-out-event', ev)
        pump(40)

    def _check_fresh(self):
        """The webview is reused between journeys: the page must have started with no local or session storage,
        no IndexedDB database and no cookie, as a plain navigation (not a reload or a history entry)."""
        started = getattr(self, '_started', None)
        if started is None:
            raise JourneyFailure('the page did not report what it started with')
        stale = {k: v for k, v in started.items() if k != 'navigation' and v not in ([], '')}
        if started.get('navigation') != 'navigate':
            stale['navigation'] = started.get('navigation')
        if stale:
            raise JourneyFailure(f'the page did not start fresh (left from the journey before?): {stale}')

    def _blank(self):
        """Shows an empty page in place of the app (so it stops running and lets go of its storage);
        False if that did not happen in time."""
        if self._resized:
            return False
        done = {}

        def on_load(_wv, event):
            if event == WebKit2.LoadEvent.FINISHED:
                done['ok'] = True

        handler = self.webview.connect('load-changed', on_load)
        self.webview.load_uri('about:blank')
        ok = pump_until(lambda: 'ok' in done, 3000)
        self.webview.disconnect(handler)
        return ok

    def close(self):
        """Ends the journey: the webview is kept for the next one (an empty page replaces the app, then the
        stored data is cleared), unless it was resized or did not blank in time: then it is destroyed."""
        t_close = time.monotonic()
        if self._blank():
            self.webview = self.window = None
            _SHELL['shell'] = self._shell
            _clear_website_data()
            self.phases['close'] = time.monotonic() - t_close
            return
        _SHELL.clear()
        self.window.destroy()
        self._shell.clear()  # it holds the view too
        # Let go of the webview before clearing: a view that is still referenced holds the clear up for seconds.
        self.webview = self.window = None
        gc.collect()
        pump(20)
        _clear_website_data()
        self.phases['close'] = time.monotonic() - t_close

    # ------------------------------------------------------------ JavaScript

    def _run(self, body, timeout_ms):
        wrapped = (
            'try { const __r = await (async () => { ' + body + ' })();'
            ' return JSON.stringify(__r === undefined ? null : __r); }'
            ' catch (e) { return JSON.stringify({ __err: String((e && e.stack) || e) }); }'
        )
        out = {}

        def cb(wv, task, _data):
            try:
                out['text'] = wv.call_async_javascript_function_finish(task).to_string()
            except GLib.Error as e:
                out['gerror'] = str(e)
            out['done'] = True

        t_script = time.monotonic()
        self.webview.call_async_javascript_function(wrapped, -1, None, None, None, None, cb, None)
        pump_until(lambda: 'done' in out, timeout_ms)
        SPENT['script'] += time.monotonic() - t_script
        if 'gerror' in out:
            raise JourneyFailure(f'script error: {out["gerror"]}')
        if 'text' not in out:
            raise JourneyFailure('script timed out')
        value = json.loads(out['text'])
        if isinstance(value, dict) and '__err' in value:
            raise ScriptThrew(f'script threw: {value["__err"]}')
        return value

    @staticmethod
    def _as_body(js):
        if re.match(r'\s*(return|const|let|var|if|for)\b', js):
            return js
        return f'return ({js});'

    @_step
    def eval(self, js, timeout=10000):
        """Runs an expression, or a function body (one that starts with `return`,
        `const`, `let`, `var`, `if` or `for`), in the page and returns its JSON
        value. `await` works."""
        return self._run(self._as_body(js), timeout)

    @_step
    def wait_for(self, js, timeout=10000):
        """Waits until the expression is truthy; fails after `timeout` ms. An
        expression that throws (an element not there yet) is retried until then."""
        body = self._as_body(js)
        end = time.monotonic() + timeout / 1000.0
        threw = None
        while True:
            try:
                last = self._run(body, 10000)
                threw = None
                if last:
                    return last
            except ScriptThrew as e:
                threw = e
            if time.monotonic() > end:
                if threw is not None:
                    raise JourneyFailure(f'timed out after {timeout} ms, and the last try threw: {threw}: {one_line(js)}')
                raise ExpectationFailed(f'timed out after {timeout} ms waiting for: {one_line(js)}')
            pump(int(POLL_S * 1000), 'poll')

    @_step
    def expect_stays(self, js, duration=1000):
        """The expression must be truthy on every poll (about every 50 ms) for
        `duration` ms. This is the regression check for "never changes"."""
        body = self._as_body(js)
        start = time.monotonic()
        polls = 0
        while time.monotonic() - start < duration / 1000.0:
            try:
                value = self._run(body, 10000)
            except ScriptThrew as e:
                raise JourneyFailure(f'threw on poll {polls + 1}, after {int((time.monotonic() - start) * 1000)} ms: {e}: {one_line(js)}') from e
            polls += 1
            if not value:
                raise ExpectationFailed(
                    f'stopped holding after {int((time.monotonic() - start) * 1000)} ms '
                    f'(poll {polls}, got {value!r}): {one_line(js)}'
                )
            pump(int(POLL_S * 1000), 'poll')

    @_step
    def expect(self, js, message=None):
        """The expression is truthy right now."""
        value = self._run(self._as_body(js), 10000)
        if not value:
            raise ExpectationFailed(message or f'expected: {one_line(js)} (got {value!r})')

    @_step
    def expect_soon(self, js, message=None, timeout=10000):
        """The expression is truthy, or becomes so within `timeout` ms. After a `settle` this says how things
        end up: too early a look fails nothing on a slow computer, and what stays wrong still fails."""
        body = self._as_body(js)
        end = time.monotonic() + timeout / 1000.0
        while not (value := self._run(body, 10000)):
            if time.monotonic() > end:
                raise ExpectationFailed(message or f'expected: {one_line(js)} (got {value!r})')
            pump(int(POLL_S * 1000), 'poll')

    # ------------------------------------------------------------ geometry

    def rect(self, selector):
        r = self._run(
            # `host >>> inner` looks inside the host's (open) shadow root.
            f'let e = document; for (const part of {json.dumps(selector)}.split(" >>> ")) {{'
            ' e = (e.shadowRoot ?? e).querySelector(part); if (!e) return null; }'
            ' const r = e.getBoundingClientRect();'
            ' return { x: r.x, y: r.y, w: r.width, h: r.height };',
            10000,
        )
        if r is None:
            raise JourneyFailure(f'no element matches {selector!r}')
        if r['w'] <= 0 or r['h'] <= 0:
            raise JourneyFailure(f'{selector!r} has no size')
        return r

    def _centre(self, selector):
        """The element's centre, once it is inside the window: a popup is laid out above it until its place
        is known, and a pointer sent there hits nothing. One that stays outside is measured as it is."""
        deadline = time.monotonic() + 2
        while True:
            r = self.rect(selector)
            x, y = r['x'] + r['w'] / 2.0, r['y'] + r['h'] / 2.0
            width, height = self._run('return [innerWidth, innerHeight];', 10000)
            if (0 <= x < width and 0 <= y < height) or time.monotonic() > deadline:
                return x, y
            pump(20)

    # ------------------------------------------------------------ input barrier

    def _on_page_ready(self, _manager, message):
        try:
            self._started = json.loads(message.get_js_value().to_string())
        except (ValueError, TypeError):
            self._started = None
        self._page_ready = True

    def _on_input_seen(self, _manager, message):
        self._seen = int(message.get_js_value().to_double())

    def _input_barrier(self, sent):
        """Waits until the page has received the `sent` key or pointer events this step synthesised
        (counted from where the previous step's barrier left the page's count). WebKit takes them
        asynchronously, so under load a step could otherwise return with keys still queued and the next
        step (a script, a click elsewhere) overtake them. A reload resets the page's count, which a
        count below the mark shows: the step then counts from zero. Events that never arrive end the
        wait after a few seconds."""
        if sent == 0:
            return
        base = self._seen_mark
        deadline = time.monotonic() + 3.0
        while True:
            seen = self._seen
            if seen < base:
                base = 0
            if seen >= base + sent or time.monotonic() >= deadline:
                break
            pump(2)
        self._seen_mark = seen

    # ------------------------------------------------------------ keyboard

    def _key_event(self, keyval, etype, state, keycode=None, group=None):
        ok, keys = self._keymap.get_entries_for_keyval(keyval)
        entry = keys[0] if ok and keys else None
        ev = Gdk.Event.new(etype)
        ev.window = self.webview.get_window()
        ev.send_event = True
        ev.time = int(time.time() * 1000) & 0xFFFFFFFF
        ev.state = state
        ev.keyval = keyval
        ev.hardware_keycode = keycode if keycode is not None else (entry.keycode if entry else 0)
        ev.group = group if group is not None else (entry.group if entry else 0)
        ev.is_modifier = 1 if Gdk.keyval_name(keyval) in KEY_MOD_BITS else 0
        ev.set_device(self._keyboard)
        return self.webview.event(ev)

    def _tap(self, keyval):
        """Press and release one key. A shifted character (an upper-case letter, `(`)
        is typed the way a keyboard does: Shift goes down first, so the events carry it."""
        ok, keys = self._keymap.get_entries_for_keyval(keyval)
        levels = [k for k in keys] if ok else []
        needs_shift = bool(levels) and all(k.level == 1 for k in levels) and not (self.mods & Gdk.ModifierType.SHIFT_MASK)
        if needs_shift:
            self.key_down('Shift')
        self._key_event(keyval, Gdk.EventType.KEY_PRESS, self.mods)
        self._key_event(keyval, Gdk.EventType.KEY_RELEASE, self.mods)
        if needs_shift:
            self.key_up('Shift')
        return 2

    @_step
    def key_down(self, name):
        """Presses a key and leaves it down (hold Shift across several steps)."""
        kv = _keyval(name)
        self._key_event(kv, Gdk.EventType.KEY_PRESS, self.mods)
        gdk_name = Gdk.keyval_name(kv)
        if gdk_name in KEY_MOD_BITS:
            self.mods |= KEY_MOD_BITS[gdk_name]
        pump(20)
        self._input_barrier(1)

    @_step
    def key_up(self, name):
        """Releases a key. A modifier's own release still carries its bit, as on a keyboard."""
        kv = _keyval(name)
        self._key_event(kv, Gdk.EventType.KEY_RELEASE, self.mods)
        gdk_name = Gdk.keyval_name(kv)
        if gdk_name in KEY_MOD_BITS:
            self.mods &= ~KEY_MOD_BITS[gdk_name]
        pump(20)
        self._input_barrier(1)

    @_step
    def key(self, name, mods=()):
        """Press and release a key with real key events; `mods` such as ['ctrl']
        are pressed first and released after, like fingers on a keyboard."""
        chord = []
        for m in mods:
            if m not in MOD_BITS:
                raise ValueError(f'unknown modifier {m!r}')
            chord.append(MOD_BITS[m])
        for _bit, mod_key in chord:
            self.key_down(mod_key)
        self._input_barrier(self._tap(_keyval(name)))
        for _bit, mod_key in reversed(chord):
            self.key_up(mod_key)
        pump(30)

    @_step
    def type(self, text):
        """Types text one key at a time."""
        sent = 0
        for ch in text:
            sent += self._tap(_keyval('Return' if ch == '\n' else ch))
            pump(8)
        self._input_barrier(sent)
        pump(30)

    @_step
    def type_fast(self, text):
        """Enters text into the focused field in one step, through WebKit's own editing command
        (`InsertText`: the path an input method's commit or a paste of plain text takes). The page sees
        what it sees for typed text, minus the keys: one `beforeinput` and one `input` (`insertText`)
        on the field, the same final value, selection and undo entry. No `keydown` or `keyup` fires, so
        use `type` where the journey is about keys (shortcuts, Esc, Enter, Tab, Vim, navigating a list)."""
        if '\n' in text:
            raise ValueError('type_fast takes one line: press Enter with `key`')
        if not text:
            return
        self.webview.execute_editing_command_with_argument('InsertText', text)
        # The command and this script reach the page's process in order: when the script answers, the input
        # (and the update the app makes for it) has been handled.
        self._run('return 1;', 5000)
        pump(10)

    # ------------------------------------------------------------ pointer

    def _pointer_event(self, etype, x, y, **fields):
        ev = Gdk.Event.new(etype)
        ev.window = self.webview.get_window()
        ev.send_event = True
        ev.time = int(time.time() * 1000) & 0xFFFFFFFF
        ev.x = x
        ev.y = y
        ev.x_root = x
        ev.y_root = y
        ev.state = fields.pop('state', self.mods)
        ev.set_device(self._pointer)
        for k, v in fields.items():
            setattr(ev, k, v)
        return self.webview.event(ev)

    def _move_to(self, x, y):
        # Approach in two steps so the page sees the pointer enter, as a hand would.
        self._pointer_event(Gdk.EventType.MOTION_NOTIFY, x - 6, y - 4)
        pump(10)
        self._pointer_event(Gdk.EventType.MOTION_NOTIFY, x, y)
        pump(30)

    @_step
    def hover(self, selector):
        """Moves the pointer to the element's centre."""
        self._move_to(*self._centre(selector))

    @_step
    def drag(self, selector, onto, dy=0.0):
        """Presses the left button on `selector`, moves in small steps to the centre of `onto` (offset
        down by `dy` of its height) and lets go: a pointer drag, as dnd-kit sees one."""
        x0, y0 = self._centre(selector)
        target = self.rect(onto)
        x1, y1 = target['x'] + target['w'] / 2.0, target['y'] + target['h'] * (0.5 + dy)
        self._move_to(x0, y0)
        self._pointer_event(Gdk.EventType.BUTTON_PRESS, x0, y0, button=1)
        pump(30)
        held = self.mods | Gdk.ModifierType.BUTTON1_MASK
        steps = 16
        for i in range(1, steps + 1):
            self._pointer_event(
                Gdk.EventType.MOTION_NOTIFY, x0 + (x1 - x0) * i / steps, y0 + (y1 - y0) * i / steps, state=held
            )
            pump(30)
        pump(60)
        self._pointer_event(Gdk.EventType.BUTTON_RELEASE, x1, y1, button=1, state=held)
        pump(30)
        self._input_barrier(2)

    @_step
    def click(self, selector):
        """Moves to the element's centre and clicks the left button."""
        x, y = self._centre(selector)
        self._move_to(x, y)
        self._pointer_event(Gdk.EventType.BUTTON_PRESS, x, y, button=1)
        pump(15)
        self._pointer_event(
            Gdk.EventType.BUTTON_RELEASE, x, y, button=1, state=self.mods | Gdk.ModifierType.BUTTON1_MASK
        )
        pump(20)
        self._input_barrier(2)

    @_step
    def scroll(self, selector, dy):
        """Scrolls the element with real wheel events until its scrollTop has
        moved by `dy` px (positive = down), or it can't move further."""
        x, y = self._centre(selector)
        self._move_to(x, y)
        sel = json.dumps(selector)
        start = self._run(f'return document.querySelector({sel}).scrollTop;', 10000)
        target = start + dy
        stalled = 0
        now = start
        for _ in range(400):
            remaining = target - now
            if abs(remaining) < 2:
                return self._settle(sel)
            self._pointer_event(
                Gdk.EventType.SCROLL,
                x,
                y,
                direction=Gdk.ScrollDirection.SMOOTH,
                delta_x=0.0,
                delta_y=1.0 if remaining > 0 else -1.0,
            )
            pump(30)
            after = self._run(f'return document.querySelector({sel}).scrollTop;', 10000)
            if abs(target - after) < 300:
                # Close to the target: let each wheel event's smooth animation finish before the next, so a
                # slow machine (frames late) cannot have several still owing their distance and overshoot.
                after = self._scroll_still(sel, after)
                if abs(target - after) <= 45:  # within half a wheel step: no event can land nearer
                    return self._settle(sel)
            stalled = stalled + 1 if after == now else 0
            now = after
            if stalled >= 4:
                return self._settle(sel)  # at the end of the scroller
        raise JourneyFailure('scrolling did not settle')

    def _scroll_still(self, sel, now):
        """The scrollTop once two reads 30 ms apart agree (at most 1 s)."""
        end = time.monotonic() + 1.0
        while time.monotonic() < end:
            pump(30)
            later = self._run(f'return document.querySelector({sel}).scrollTop;', 10000)
            if later == now:
                break
            now = later
        return now

    def _settle(self, sel):
        """Waits for smooth-scroll animation to finish: scrollTop unchanged for 200 ms."""
        last, since = None, time.monotonic()
        while time.monotonic() - since < 0.2:
            now = self._run(f'return document.querySelector({sel}).scrollTop;', 10000)
            if now != last:
                last, since = now, time.monotonic()
            pump(30)

    # ------------------------------------------------------------ screenshots

    def shot(self, path):
        out = {}

        def cb(wv, task, _data):
            try:
                out['surface'] = wv.get_snapshot_finish(task)
            except GLib.Error as e:
                out['err'] = str(e)
            out['done'] = True

        self.webview.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, cb, None)
        pump_until(lambda: 'done' in out, 10000)
        if 'surface' not in out:
            return False
        out['surface'].write_to_png(str(path))
        return True

    def notifications(self):
        """What the app showed through the page's recording `Notification` (`notifications=True`): a list of
        {title, body, tag, closed}. Check counts and tags; a failure message never needs the text."""
        return self._run('return window.__notified;', 5000)

    @_step
    def click_notification(self, index):
        """The user clicking a shown notification: runs the `onclick` the app gave it (the same handler
        the desktop adapter's click would reach)."""
        self._run(f'const n = window.__notifiedInstances.at({int(index)}); if (!n || !n.onclick) throw new Error("no such notification"); n.onclick(); return 1;', 5000)

    def pixel(self, x, y):
        """The colour (r, g, b) of the window's pixel at page position (x, y), from a real snapshot of what is painted."""
        out = {}

        def cb(wv, task, _data):
            try:
                out['surface'] = wv.get_snapshot_finish(task)
            except GLib.Error as e:
                out['err'] = str(e)
            out['done'] = True

        self.webview.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, cb, None)
        pump_until(lambda: 'done' in out, 10000)
        if 'surface' not in out:
            raise JourneyFailure(f'no snapshot: {out.get("err")}')
        surface = out['surface']
        scale = surface.get_width() / WIDTH
        data, stride = surface.get_data(), surface.get_stride()
        i = int(y * scale) * stride + int(x * scale) * 4
        b, g, r = data[i], data[i + 1], data[i + 2]  # little-endian ARGB32
        return r, g, b

    def page_errors(self):
        """What the page reported: uncaught errors, unhandled rejections and `console.error`
        calls (the app and React log failures that way), minus the noise named below.
        Fails when the page can't answer, so a hung or crashed page never reads as clean."""
        try:
            errors = self._run('return window.__errors || [];', 5000)
        except JourneyFailure as e:
            raise JourneyFailure(f'the page did not respond at the end of the journey: {e}') from e
        return [e for e in errors if not any(e.startswith(p) for p in IGNORED_PAGE_ERRORS)]
