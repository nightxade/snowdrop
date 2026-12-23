"""
The daemon tier: a journey that runs the web build against the real snowdrop-daemon, with the daemon
talking to `fake-signal` (a fake Signal and a scripted cast, snowdrop-daemon's crates/scenario).

Every process here is the runner's own child, in its own process group, and is stopped when the journey
ends, when the runner exits for any reason (`atexit`), and, as a last resort, when the runner is killed
(the kernel sends the child SIGKILL: PR_SET_PDEATHSIG). Nothing is ever stopped by name.

What a worker starts, and when:
- once per worker: a `vite preview` of the journey bundle whose `/signal-cli` proxy points at a fixed
  loopback port (the worker's daemon port). The page's origin is that preview, so the same-origin proxy
  the web build uses is the real one.
- per journey: a fresh config directory, `fake-signal --config <dir>`, an account written into it, and
  the test-seams daemon in HTTP mode on the worker's daemon port. Journeys in a worker run one after
  another, so the port is free again by the next one.

Binaries (build them first, see journeys/README or `run.py --help`):
    cargo build -p snowdrop-daemon --features test-seams --target-dir target/scenario-daemon
    cargo build -p sd-scenario --bin fake-signal
found in the daemon repo's target directory, or at $SNOWDROP_DAEMON_BIN / $SNOWDROP_FAKE_SIGNAL_BIN.
"""
import atexit
import ctypes
import json
import os
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DAEMON_REPO = Path(os.environ.get('SNOWDROP_DAEMON_REPO', ROOT.parent / 'snowdrop-daemon'))
BUNDLE = ROOT / 'dist-journey'
VITE = ROOT / 'node_modules' / 'vite' / 'bin' / 'vite.js'

# Slower than the mock tier's steps: a message crosses the fake server, the daemon's receive pipeline,
# the SSE stream and the adapter.
ARRIVAL_MS = 15000


class WorldError(Exception):
    """The daemon tier itself failed (a binary missing, a process that did not start, a command refused)."""


def daemon_binary():
    return Path(os.environ.get('SNOWDROP_DAEMON_BIN') or DAEMON_REPO / 'target' / 'scenario-daemon' / 'debug' / 'snowdrop-daemon')


def fake_signal_binary():
    return Path(os.environ.get('SNOWDROP_FAKE_SIGNAL_BIN') or DAEMON_REPO / 'target' / 'debug' / 'fake-signal')


def check_prerequisites():
    """A message naming what is missing and how to build it, or None."""
    missing = []
    if not daemon_binary().exists():
        missing.append(f'the test-seams daemon at {daemon_binary()}: cargo build -p snowdrop-daemon --features test-seams --target-dir target/scenario-daemon (in {DAEMON_REPO})')
    if not fake_signal_binary().exists():
        missing.append(f'fake-signal at {fake_signal_binary()}: cargo build -p sd-scenario --bin fake-signal (in {DAEMON_REPO})')
    if not BUNDLE.is_dir():
        missing.append(f'the journey bundle {BUNDLE}: npm run journeys builds it')
    if not VITE.exists():
        missing.append(f'{VITE}: npm install')
    if shutil.which('node') is None:
        missing.append('node')
    return None if not missing else 'the daemon tier needs: ' + '; '.join(missing)


# ---------------------------------------------------------------- child processes

_CHILDREN = []


def _die_with_parent():
    """In the child, before exec: it gets SIGKILL when the runner dies, however that happens."""
    try:
        ctypes.CDLL('libc.so.6', use_errno=True).prctl(1, signal.SIGKILL)  # PR_SET_PDEATHSIG
    except OSError:
        pass


def spawn(argv, **kwargs):
    proc = subprocess.Popen(argv, start_new_session=True, preexec_fn=_die_with_parent, **kwargs)
    _CHILDREN.append(proc)
    return proc


def stop(proc, grace=5.0):
    """SIGTERM the child's group, SIGKILL what is left after `grace` seconds, and reap it."""
    if proc in _CHILDREN:
        _CHILDREN.remove(proc)
    for sig, wait in ((signal.SIGTERM, grace), (signal.SIGKILL, 5.0)):
        try:
            os.killpg(proc.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        end = time.monotonic() + wait
        while time.monotonic() < end:
            if proc.poll() is not None:
                return
            time.sleep(0.01)
    proc.poll()


def stop_all():
    for proc in list(_CHILDREN):
        stop(proc, grace=2.0)


atexit.register(stop_all)


def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


def http_ok(url, timeout=2.0):
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            return 200 <= response.status < 300
    except OSError:
        return False


def wait_until(predicate, seconds, what, proc=None):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if proc is not None and proc.poll() is not None:
            raise WorldError(f'{what}: the process exited ({proc.returncode})')
        if predicate():
            return
        time.sleep(0.02)
    raise WorldError(f'{what}: not ready after {seconds:.0f} s')


# ---------------------------------------------------------------- fake-signal

class FakeSignal:
    """`fake-signal --config <dir>` and its JSON-line protocol (snowdrop-daemon crates/scenario/README.md)."""

    def __init__(self, config):
        self.proc = spawn([str(fake_signal_binary()), '--config', str(config)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)
        self._buffer = b''
        self.hello = json.loads(self._line(30.0))

    def _line(self, timeout):
        end = time.monotonic() + timeout
        fd = self.proc.stdout.fileno()
        while b'\n' not in self._buffer:
            left = end - time.monotonic()
            if left <= 0:
                raise WorldError('fake-signal did not answer in time')
            if select.select([fd], [], [], left)[0]:
                chunk = os.read(fd, 65536)
                if not chunk:
                    raise WorldError('fake-signal exited')
                self._buffer += chunk
        line, _, self._buffer = self._buffer.partition(b'\n')
        return line.decode()

    def call(self, cmd, timeout=20.0, **fields):
        self.proc.stdin.write((json.dumps({'cmd': cmd, **fields}) + '\n').encode())
        reply = json.loads(self._line(timeout))
        if not reply.get('ok'):
            raise WorldError(f'fake-signal {cmd}: {reply.get("error")}')
        return reply

    def quit(self):
        try:
            self.proc.stdin.write(b'{"cmd":"quit"}\n')
            self.proc.stdin.close()
        except OSError:
            pass
        stop(self.proc, grace=3.0)


# ---------------------------------------------------------------- the worker's preview server

class Preview:
    """One `vite preview` of the journey bundle per worker. Its `/signal-cli` proxy goes to `daemon_port`."""

    def __init__(self):
        self.daemon_port = free_port()
        port = free_port()
        self.url = f'http://127.0.0.1:{port}/'
        if os.environ.get('SNOWDROP_JOURNEY_SERVER') == 'vite':
            env = {**os.environ, 'SNOWDROP_SIGNAL_CLI_URL': f'http://127.0.0.1:{self.daemon_port}'}
            argv = [shutil.which('node'), str(VITE), 'preview', '--mode', 'journey', '--outDir', BUNDLE.name, '--host', '127.0.0.1', '--port', str(port), '--strictPort']
            self.proc = spawn(argv, cwd=ROOT, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        else:
            argv = [sys.executable, str(Path(__file__).with_name('forwarder.py')), '--port', str(port), '--daemon-port', str(self.daemon_port), '--root', str(BUNDLE)]
            self.proc = spawn(argv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        wait_until(lambda: http_ok(self.url), 30, 'vite preview', self.proc)


_PREVIEW = {}


def preview():
    if 'preview' not in _PREVIEW:
        _PREVIEW['preview'] = Preview()
    return _PREVIEW['preview']


# ---------------------------------------------------------------- the world

class World:
    """A fake Signal with an account linked to a running daemon, and the people who write to it.

    `receive` is the daemon's `--receive-mode`. `on-connection` (the default here) receives only while
    the page's event stream is open, so what arrives earlier waits at the server and is delivered once
    the page connects; `on-start` receives from the start, so the page misses what came before it.
    """

    def __init__(self, receive='on-connection', linked=True):
        self.dir = Path(tempfile.mkdtemp(prefix='snowdrop-journey-'))
        self.fake = None
        self.daemon = None
        self._contacts = []
        self._groups = []
        try:
            problem = check_prerequisites()
            if problem:
                raise WorldError(problem)
            self.preview = preview()
            self.url = self.preview.url
            self.fake = FakeSignal(self.dir)
            # Unlinked: no account yet; `phone()` makes the phone that links it (see `approve_link`).
            self.account = self.fake.call('account', n=1) if linked else None
            self._receive = receive
            self.start_daemon()
        except BaseException:
            self.stop()
            raise

    def start_daemon(self):
        """Starts the daemon over this world's config directory and waits until it answers (also after `stop_daemon`)."""
        self.daemon = spawn(
            [
                str(daemon_binary()), '--config', str(self.dir),
                '--test-server', self.fake.hello['address'], '--test-ca', self.fake.hello['ca'],
                '--test-trust-root', self.fake.hello['trust_root'],
                'daemon', '--http', f'127.0.0.1:{self.preview.daemon_port}', f'--receive-mode={self._receive}',
            ],
            stdout=subprocess.DEVNULL,
            stderr=open(self.dir / 'daemon.log', 'ab'),
        )
        check = f'http://127.0.0.1:{self.preview.daemon_port}/api/v1/check'
        try:
            wait_until(lambda: http_ok(check), 30, 'the daemon', self.daemon)
        except WorldError as exc:
            raise WorldError(f'{exc}; its log ends: {self.log_tail()}') from exc

    def stop_daemon(self):
        """Stops the daemon (the one this world started, by its process group); the fake Signal and the config stay."""
        if self.daemon is not None:
            stop(self.daemon, grace=3.0)
            self.daemon = None

    def log_tail(self, lines=5):
        """The daemon's last log lines (it logs no personal data, daemon D8)."""
        try:
            return ' | '.join((self.dir / 'daemon.log').read_text(errors='replace').splitlines()[-lines:])
        except OSError:
            return ''

    def rpc(self, method, params=None):
        """One JSON-RPC call straight to the daemon (what the page does through its proxy); returns the whole reply."""
        body = json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': method, **({'params': params} if params else {})}).encode()
        request = urllib.request.Request(
            f'http://127.0.0.1:{self.preview.daemon_port}/api/v1/rpc', data=body, headers={'Content-Type': 'application/json'}
        )
        try:
            with urllib.request.urlopen(request, timeout=20) as response:
                return json.loads(response.read())
        except OSError as exc:
            raise WorldError(f'{method}: {exc}') from exc

    def contact(self, name, accepted=True):
        """A person who can write to us. Known to the account (a profile is on file, nothing is fetched), and,
        unless `accepted=False`, someone we have accepted, so their chat is an ordinary one; otherwise they are
        a stranger, and the app shows their chat as a message request. They have no display name until they publish a
        profile (`Contact.publishes_profile`) or our phone syncs one (`phone_contacts`): until then the app titles the
        chat by their number (`Contact.number`). Like a contact whose profile key we hold, they take sealed sender
        (the daemon sends typing sealed only, as signal-cli does)."""
        n = len(self._contacts) + 1
        reply = self.fake.call('contact', n=n, befriend=True, sealed=True)
        contact = Contact(self, name, n, reply)
        self._contacts.append(contact)
        if accepted:
            answer = self.rpc('sendMessageRequestResponse', {'recipient': [contact.aci], 'type': 'accept'})
            if 'error' in answer:
                raise WorldError(f'accepting {name}: {answer["error"].get("message")}')
        return contact

    def group(self, title, creator, members=()):
        """A group on the fake groups server: `creator` makes it and adds us and `members`. We learn of it when
        someone writes to it (`Group.says`)."""
        n = len(self._groups) + 1
        self.fake.call('group', n=n, creator=creator.n, title=title, members=[m.n for m in members])
        group = Group(self, title, n)
        self._groups.append(group)
        return group

    def sticker_pack(self, title='Journey pack', n=1, pack_id=None, pack_key=None, installed=False):
        """A sticker pack on the fake CDN (`n` tiny stickers); returns what `Contact.sends_sticker` takes."""
        import base64
        pack = {'pack_id': pack_id or ('0a' * 16), 'pack_key': pack_key or ('bc' * 32)}
        webp = base64.b64encode(b'RIFF\x1a\x00\x00\x00WEBPVP8L\x0d\x00\x00\x00\x2f\x00\x00\x00\x10\x07\x10\x11\x11\x88\x88\xfe\x07\x00').decode()
        stickers = [{'id': i, 'emoji': '😀', 'data': webp} for i in range(n)]
        self.fake.call('sticker_pack', title=title, stickers=stickers, installed=installed, **pack)
        return pack

    def our_profile(self, given_name='Journey'):
        """Our own profile exists (at the fake's profile server, and as our phone's storage holds it), as it does for a
        real linked account. Needed before anything that uses our profile key: making a group, editing our profile.
        Call it after the contacts are made and before the page opens."""
        self.fake.call('our_profile', given_name=given_name)

    def profile_writes(self):
        """How many times our profile was written to the server, and the body of the last write (`(count, last)`)."""
        reply = self.fake.call('profile_writes')
        return reply['count'], reply['last']

    def accepts_uploads(self):
        """The fake Signal takes the attachments we send (it hands out upload forms and the fake CDN takes the bytes)."""
        self.fake.call('accept_uploads')

    def phone(self, history=False):
        """Our phone, the account's primary device: it is told what we do on this device (sync messages), which
        `phone_sent` shows. Call it before the page opens, so the daemon knows the device when it first sends. On an
        unlinked world, `history` makes it a phone with old messages to hand over when it links (the golden archive
        sd-history's tests use)."""
        self._phone_seen = []
        self.fake.call('phone', history=history)

    def phone_contacts(self, *entries):
        """Our phone syncs its contact list: each entry is `(contact, name)` or `(contact, name, avatar_base64)`."""
        contacts = [{'contact': c.n, 'name': name, **({'avatar': rest[0]} if rest else {})} for c, name, *rest in entries]
        self.fake.call('phone_contacts', contacts=contacts)

    def group_state(self, master_key):
        """What the groups server holds for a group: `title`, `members`, `admins` (ACIs), `avatar`, `link`, `announcements_only`."""
        return self.fake.call('group_state', master_key=master_key)

    def phone_configuration(self, read_receipts=None, typing_indicators=None, link_previews=None):
        """Our phone syncs its privacy settings (those given), as it does when they change. Call `phone()` first; the
        daemon takes them in when it connects."""
        fields = {'read_receipts': read_receipts, 'typing_indicators': typing_indicators, 'link_previews': link_previews}
        self.fake.call('phone_configuration', **{k: v for k, v in fields.items() if v is not None})

    def approve_link(self, page):
        """The phone scans the link code the page shows and approves it (the daemon was started unlinked). Blocks
        until the code is on the page; the page keeps running meanwhile."""
        from harness import pump_until

        if not pump_until(lambda: bool(page.eval('window.__linkUri || ""')), 15000):
            raise WorldError('the page never asked the daemon for a link code')
        # The page asks the daemon to finish the link as soon as it has the code; let it, as the fake waits for that.
        pump_until(lambda: False, 500)
        self.fake.call('approve_link', uri=page.eval('window.__linkUri'))

    def phone_sent(self, *keys):
        """What our phone was told (`sync_kinds`, `transcript`, ...) that carries all of `keys`, since `phone()`."""
        self._phone_seen += self.fake.call('inbox', who='phone')['messages']
        return [m for m in self._phone_seen if all(k in m for k in keys)]

    def drop_connections(self):
        """The server closes the daemon's chat connection; the daemon reconnects by itself."""
        self.fake.call('drop_connections')

    def fail_next(self, verb, path, status, times=1, retry_after=None):
        """The next `times` requests to that chat route get `status` instead of the normal answer."""
        fields = {'verb': verb, 'path': path, 'status': status, 'times': times}
        if retry_after is not None:
            fields['retry_after'] = retry_after
        self.fake.call('fail_next', **fields)

    def queue_empty(self):
        self.fake.call('queue_empty')

    def state(self):
        """The server's view: `connections` opened, `acked` and `unacked` queue entries."""
        return self.fake.call('state')

    def phone_inbox(self):
        """What the server delivered to our phone (the primary device) since the last call."""
        return self.fake.call('inbox', who='phone')['messages']

    def stop(self):
        self.stop_daemon()
        if self.fake is not None:
            self.fake.quit()
        shutil.rmtree(self.dir, ignore_errors=True)


class Group:
    """A group made by `World.group`."""

    def __init__(self, world, title, n):
        self.world, self.title, self.n = world, title, n

    def says(self, contact, text):
        """`contact` writes to the group; returns the timestamp."""
        return self.world.fake.call('group_says', group=self.n, contact=contact.n, text=text)['timestamp']

    def adds(self, editor, member):
        """`editor` adds `member` to the group on the server; returns the group's new revision."""
        return self.world.fake.call('group_edit', group=self.n, contact=editor.n, member=member.n, edit='add_member')['revision']

    def removes(self, editor, member):
        """`editor` removes `member` from the group on the server; returns the group's new revision."""
        return self.world.fake.call('group_edit', group=self.n, contact=editor.n, member=member.n, edit='remove_member')['revision']

    def only_admins_may_send(self, editor, on=True):
        """`editor` turns "only admins can send messages" on or off; returns the group's new revision."""
        return self.world.fake.call('group_edit', group=self.n, contact=editor.n, edit='announcements_only', on=on)['revision']


class Contact:
    """One person of the cast: thin wrappers over fake-signal's commands. Timestamps are ours to keep."""

    def __init__(self, world, name, n, reply):
        self.world, self.name, self.n = world, name, n
        self.number, self.aci = reply['number'], reply['aci']
        self._received = []

    def _call(self, cmd, **fields):
        return self.world.fake.call(cmd, contact=self.n, **fields)

    def says(self, text, expire_timer=None, preview=None):
        """Sends us a text (under a disappearing-messages timer of `expire_timer` seconds, if given, and with a link
        `preview`: `url`, `title`, `description`, `image` as base64 PNG); returns its timestamp."""
        fields = {} if expire_timer is None else {'expire_timer': expire_timer}
        if preview is not None:
            fields['preview'] = preview
        return self._call('says', text=text, **fields)['timestamp']

    def publishes_profile(self, given_name, family_name=None, avatar=None):
        """Publishes their profile (again: a rename), `avatar` as base64. The daemon's copy is made due for a refresh, as
        it is once six hours have passed, so the next listing of contacts reads it."""
        fields = {'given_name': given_name}
        if family_name is not None:
            fields['family_name'] = family_name
        if avatar is not None:
            fields['avatar'] = avatar
        self._call('profile', **fields)

    def reacts(self, emoji, to, remove=False, author=None):
        """Reacts to a message sent at `to` (a timestamp, or an inbox message dict). It is ours unless `author`
        (an ACI) says otherwise; for their own message, pass `author=ada.aci`."""
        stamp = to['timestamp'] if isinstance(to, dict) else to
        fields = {'emoji': emoji, 'target_timestamp': stamp, 'remove': remove}
        if author is not None:
            fields['target_author'] = author
        return self._call('reacts', **fields)['timestamp']

    def replies_to(self, text, to, quote_text='', author=None):
        """Writes `text` quoting the message sent at `to` (a timestamp or an inbox dict). The quoted message is ours
        unless `author` (an ACI) says otherwise; for their own message, pass `author=ada.aci`."""
        stamp = to['timestamp'] if isinstance(to, dict) else to
        fields = {'text': text, 'quote_timestamp': stamp, 'quote_text': quote_text}
        if author is not None:
            fields['quote_author'] = author
        return self._call('quotes', **fields)['timestamp']

    def mentions_us(self, text, start, length=1):
        """Writes `text` with a mention of us over `start`..`start + length` (UTF-16 units; the placeholder is U+FFFC)."""
        return self._call('mentions', text=text, start=start, length=length)['timestamp']

    def sends_file(self, name, content_type, text=None, size=64, data=None, voice_note=False, view_once=False):
        """Sends a message with one attachment (`data` is base64, else `size` filler bytes) and an optional caption; as a voice note or to be viewed once if asked."""
        fields = {'name': name, 'content_type': content_type, 'size': size, 'voice_note': voice_note, 'view_once': view_once}
        if text is not None:
            fields['text'] = text
        if data is not None:
            fields['data'] = data
        return self._call('attaches', **fields)['timestamp']

    def deletes(self, target):
        """Deletes their own message sent at `target` for everyone."""
        return self._call('deletes', target_timestamp=target['timestamp'] if isinstance(target, dict) else target)['timestamp']

    def edits(self, target, text):
        """Edits their own message sent at `target`."""
        return self._call('edits', target_timestamp=target, text=text)['timestamp']

    def sends_sticker(self, pack, sticker_id=0, emoji='😀'):
        """Sends a sticker of a pack made by `World.sticker_pack`."""
        return self._call('sticks', pack_id=pack['pack_id'], pack_key=pack['pack_key'], sticker_id=sticker_id, emoji=emoji)['timestamp']

    def reinstalls(self):
        """The person reinstalls Signal: their identity key changes on all their devices, and what they send next comes
        under the new key (the fake's `reinstall`)."""
        return self._call('reinstall')

    def sets_timer(self, seconds):
        """Sets the chat's disappearing-messages timer (0: off)."""
        return self._call('timer', seconds=seconds)['timestamp']

    def sent(self, *keys):
        """Every message this person has been sent so far that carries all of `keys` (`quote`, `reaction`, `delete`, `edit`,
        `attachments`, `typing`, `timer_update`, ...), oldest first."""
        self.inbox()
        return [m for m in self._received if all(k in m for k in keys)]

    def _stamps(self, which):
        if not which:
            which = [m for m in self._received if 'text' in m]
        return [m['timestamp'] if isinstance(m, dict) else m for m in which]

    def delivered(self, *which):
        """Delivery receipts for our messages (all we have sent them, by default)."""
        return self._call('receipt', type='delivery', timestamps=self._stamps(which))['timestamp']

    def reads(self, *which):
        """Read receipts for our messages (all we have sent them, by default)."""
        return self._call('receipt', type='read', timestamps=self._stamps(which))['timestamp']

    def types(self):
        return self._call('typing', action='started')['timestamp']

    def stops_typing(self):
        return self._call('typing', action='stopped')['timestamp']

    def inbox(self):
        """What the server delivered to this person since the last call; also remembered for `reads`."""
        messages = self._call('inbox')['messages']
        self._received += messages
        return messages

    def receipts(self):
        """Every receipt (`{'type', 'timestamps'}`) this person has been sent so far: our read receipts show here."""
        self.inbox()
        return [m['receipt'] for m in self._received if 'receipt' in m]

    def texts(self):
        """Every text this person received, so far, oldest first (what they were sent since the first call too)."""
        self.inbox()
        return [m['text'] for m in self._received if 'text' in m]
