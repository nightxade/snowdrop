/**
 * The journey build's stand-in for the desktop's config folder (docs/DESKTOP.md, "Settings files").
 *
 * Journeys drive the browser build in real WebKitGTK, which has no Tauri IPC. This `vite preview`
 * middleware gives the page a plain directory to read and write instead, so a journey can edit the
 * files from outside, the way a dotfiles tool does, and see the open app react. The Rust side
 * (src-tauri/src/configdir.rs) is covered by cargo tests.
 *
 * Only `vite preview --mode journey` mounts it, and only when `SNOWDROP_JOURNEY_CONFIG_DIR` names a
 * directory (made by scripts/journeys.mjs, never the user's real config folder). Each journey has
 * its own sub-folder, named in the URL, because journeys run side by side.
 */
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { Plugin } from 'vite';

export const JOURNEY_CONFIG_PATH = '/__journey-config';
export const JOURNEY_CONFIG_ENV = 'SNOWDROP_JOURNEY_CONFIG_DIR';

const NAME = /^[a-z0-9_]{1,80}$/u;
const REL = /^(?:config\.json|custom\.css|themes\/[A-Za-z0-9][A-Za-z0-9._-]{0,79}\.json)$/u;

/** Every config file under `dir`, by relative name. */
export function listConfigFiles(dir: string): Record<string, string> {
  const out: Record<string, string> = {};
  const add = (rel: string): void => {
    const file = path.join(dir, rel);
    if (existsSync(file)) out[rel] = readFileSync(file, 'utf8');
  };
  add('config.json');
  add('custom.css');
  const themes = path.join(dir, 'themes');
  if (existsSync(themes)) {
    for (const name of readdirSync(themes)) {
      if (REL.test(`themes/${name}`)) add(`themes/${name}`);
    }
  }
  return out;
}

function body(req: IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    req.on('data', (c: Buffer) => chunks.push(c));
    req.on('end', () => {
      resolve(Buffer.concat(chunks).toString('utf8'));
    });
    req.on('error', reject);
  });
}

function reply(res: ServerResponse, status: number, text = '', type = 'text/plain'): void {
  res.statusCode = status;
  res.setHeader('Content-Type', type);
  res.end(text);
}

export function journeyConfig(): Plugin {
  return {
    name: 'snowdrop:journey-config',
    configurePreviewServer(server) {
      const base = process.env[JOURNEY_CONFIG_ENV];
      if (!base || server.config.mode !== 'journey') return;
      server.middlewares.use(JOURNEY_CONFIG_PATH, (req, res, next) => {
        const url = new URL(req.url ?? '/', 'http://journey.invalid');
        const name = url.pathname.split('/').filter(Boolean)[0] ?? '';
        if (!NAME.test(name)) {
          next();
          return;
        }
        const dir = path.join(base, name);
        const rel = url.searchParams.get('rel') ?? '';
        void (async () => {
          if (req.method === 'GET') {
            reply(res, 200, JSON.stringify(listConfigFiles(dir)), 'application/json');
          } else if (req.method === 'PUT' && REL.test(rel)) {
            const target = path.join(dir, rel);
            mkdirSync(path.dirname(target), { recursive: true });
            // Atomic, like the app and like a dotfiles tool: write aside, then rename.
            const temp = `${target}.journey-tmp`;
            writeFileSync(temp, await body(req));
            renameSync(temp, target);
            reply(res, 204);
          } else if (req.method === 'DELETE' && REL.test(rel)) {
            rmSync(path.join(dir, rel), { force: true });
            reply(res, 204);
          } else {
            reply(res, 400, 'bad request');
          }
        })().catch((error: unknown) => {
          reply(res, 500, String(error));
        });
      });
    },
  };
}
