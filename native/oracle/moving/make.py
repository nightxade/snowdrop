"""Makes `crates/moving/tests/golden/old`: the storage of the web app, as WebKitGTK writes it.

Run by hand when that storage changes, from the repository's root: `python3 native/oracle/moving/make.py`.
Everything in it is made up, and nothing is shown on a screen or read from the user's folders.
"""

import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = ROOT / 'native/crates/moving/tests/golden'
SECONDS = 60


def bundle(folder):
    """The TypeScript as one script."""
    config = folder / 'vite.config.mjs'
    config.write_text(
        'export default ' + json.dumps({
            'root': str(HERE),
            'logLevel': 'error',
            'resolve': {'alias': {'@': str(ROOT / 'src')}},
            'build': {
                'outDir': str(folder / 'built'),
                'lib': {'entry': str(HERE / 'write.ts'), 'formats': ['es'], 'fileName': 'write'},
            },
        })
    )
    vite = ROOT / 'node_modules/.bin/vite'
    subprocess.run([vite, 'build', '--config', config], check=True, cwd=ROOT)
    return next((folder / 'built').glob('write.*js')).read_bytes()


def write(folder):
    """In the process that has a display: opens the page, and prints what it says it wrote."""
    import gi

    gi.require_version('Gtk', '3.0')
    gi.require_version('WebKit2', '4.1')
    from gi.repository import Gio, GLib, Gtk, WebKit2

    script = bundle(folder)
    manager = WebKit2.WebsiteDataManager(
        base_data_directory=str(folder / 'data'), base_cache_directory=str(folder / 'cache')
    )
    context = WebKit2.WebContext.new_with_website_data_manager(manager)

    def answer(request):
        is_script = request.get_path() == '/write.js'
        body = script if is_script else b'<script type="module" src="/write.js"></script>'
        kind = 'text/javascript' if is_script else 'text/html'
        request.finish(Gio.MemoryInputStream.new_from_data(body), len(body), kind)

    # The address of the desktop app.
    context.register_uri_scheme('tauri', answer)
    context.get_security_manager().register_uri_scheme_as_secure('tauri')
    view = WebKit2.WebView.new_with_context(context)
    said = []

    def written(_, result):
        said.append(result.get_js_value().to_string())
        # It writes to the disk a little later.
        GLib.timeout_add(1500, Gtk.main_quit)

    content = view.get_user_content_manager()
    content.connect('script-message-received::written', written)
    content.register_script_message_handler('written')
    window = Gtk.OffscreenWindow()
    window.add(view)
    window.show_all()
    view.load_uri('tauri://localhost/')
    GLib.timeout_add_seconds(SECONDS, Gtk.main_quit)
    Gtk.main()
    if not said or said[0].startswith('failed'):
        raise SystemExit(said[0] if said else 'WebKit said nothing')
    (folder / 'found.json').write_text(json.dumps(json.loads(said[0]), indent=1, ensure_ascii=False) + '\n')


def settle(file):
    """One file without its log, always the same way."""
    with sqlite3.connect(file) as database:
        database.execute('PRAGMA journal_mode = DELETE')
    database.close()


def main():
    sys.path.insert(0, str(ROOT / 'journeys'))
    from run import broadway

    with tempfile.TemporaryDirectory(prefix='snowdrop-moving-') as made, broadway() as display:
        folder = Path(made)
        env = {**display, 'HOME': made, 'DBUS_SESSION_BUS_ADDRESS': 'disabled:'}
        subprocess.run([sys.executable, __file__, 'write', made], check=True, env=env)
        # `keys.json` is not made here: a test of the shell writes it (`the_old_apps_keys`).
        for old in ['old/databases', 'old/localstorage']:
            shutil.rmtree(TARGET / old, ignore_errors=True)
        for part in ['databases/indexeddb', 'localstorage']:
            for file in (folder / 'data' / part).rglob('*'):
                if file.suffix in ('.sqlite3', '.localstorage'):
                    settle(file)
                    place = TARGET / 'old' / file.relative_to(folder / 'data')
                    place.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(file, place)
        shutil.copyfile(folder / 'found.json', TARGET / 'found.json')


if __name__ == '__main__':
    if sys.argv[1:2] == ['write']:
        write(Path(sys.argv[2]))
    else:
        main()
