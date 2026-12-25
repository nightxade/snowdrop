"""
The daemon tier's web server: the journey bundle from a directory, and `/signal-cli/...` forwarded to the daemon's
HTTP port (the same-origin path the web build uses, with the prefix stripped and the Host header rewritten to the
daemon's loopback address, as Vite's proxy does). A small stand-in for `vite preview` that the harness controls:
the daemon's port is fixed for the worker, and the event stream is relayed chunk by chunk as it arrives, each
event followed by an SSE comment (see the note where it is written).

    python3 forwarder.py --port 4000 --daemon-port 4001 --root dist-journey
"""
import argparse
import http.client
import mimetypes
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlsplit

PREFIX = '/signal-cli'
mimetypes.add_type('application/wasm', '.wasm')
mimetypes.add_type('text/javascript', '.js')


class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    root = Path('.')
    daemon_port = 0

    def log_message(self, *_args):
        pass

    def _forward(self):
        length = int(self.headers.get('Content-Length') or 0)
        body = self.rfile.read(length) if length else None
        upstream = http.client.HTTPConnection('127.0.0.1', self.daemon_port, timeout=None)
        try:
            headers = {k: v for k, v in self.headers.items() if k.lower() in ('content-type', 'accept', 'last-event-id', 'cache-control')}
            upstream.request(self.command, self.path[len(PREFIX):] or '/', body=body, headers=headers)
            daemon_socket = upstream.sock
            response = upstream.getresponse()
            streaming = response.getheader('Content-Type', '').startswith('text/event-stream')
            self.send_response(response.status)
            for name in ('Content-Type',):
                if response.getheader(name):
                    self.send_header(name, response.getheader(name))
            if streaming:
                self.send_header('Cache-Control', 'no-store')
                self.send_header('Transfer-Encoding', 'chunked')
                self.end_headers()
                self.wfile.flush()
                threading.Thread(target=self._end_with_the_page, args=(daemon_socket,), daemon=True).start()
                while True:
                    data = response.read1(65536)
                    if not data:
                        break
                    # WebKitGTK's fetch stream hands a page everything after the first ~123 bytes of an event only
                    # when the next bytes arrive (measured with a plain server too: it is not the daemon or Vite).
                    # A comment line after each event is ignored by every SSE parser and releases the event at once.
                    self.wfile.write(b'%x\r\n' % len(data) + data + b'\r\n')
                    self.wfile.flush()
                    time.sleep(0.03)  # a separate read for the page: bytes that arrive in the same read do not release it
                    self.wfile.write(b'2\r\n:\n\r\n')
                    self.wfile.flush()
                self.wfile.write(b'0\r\n\r\n')
                self.close_connection = True
                return
            data = response.read()
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except (OSError, http.client.HTTPException):
            if not self.wfile.closed:
                self.close_connection = True
        finally:
            upstream.close()

    def _end_with_the_page(self, daemon_socket):
        """Ends the daemon's stream as soon as the page has gone (a reload), as a direct connection would. Otherwise the
        next message is handed to a page that no longer exists, and lost."""
        try:
            if self.connection.recv(1, socket.MSG_PEEK):
                return
        except OSError:
            pass
        try:
            daemon_socket.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass

    def do_GET(self):
        if self.path.startswith(PREFIX + '/'):
            return self._forward()
        path = unquote(urlsplit(self.path).path)
        target = (self.root / path.lstrip('/')).resolve()
        if path.endswith('/') or not target.is_file():
            target = self.root / 'index.html'
        if self.root.resolve() not in (target.resolve(), *target.resolve().parents):
            self.send_error(403)
            return
        data = target.read_bytes()
        self.send_response(200)
        self.send_header('Content-Type', mimetypes.guess_type(target.name)[0] or 'application/octet-stream')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.path.startswith(PREFIX + '/'):
            return self._forward()
        self.send_error(404)

    do_PUT = do_DELETE = do_POST


class Server(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def server_bind(self):
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        super().server_bind()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--port', type=int, required=True)
    ap.add_argument('--daemon-port', type=int, required=True)
    ap.add_argument('--root', required=True)
    args = ap.parse_args()
    Handler.root = Path(args.root).resolve()
    Handler.daemon_port = args.daemon_port
    server = Server(('127.0.0.1', args.port), Handler)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == '__main__':
    sys.exit(main())
