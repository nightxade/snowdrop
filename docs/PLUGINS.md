# Writing plugins

A plugin is an object with a `start(ctx)` function. `ctx` is the whole API: everything registered
through it is removed when the plugin stops, and a failing plugin does not take down the app.

**Plugins are compiled into the app.** There is no loading of third-party files. They run with the app's
full rights, so only add code you trust. Users switch them on and off in **Settings → Plugins**.

The exact types are in [types.ts](../src/core/plugins/types.ts),
[registries.ts](../src/core/plugins/registries.ts) and
[settings.ts](../src/core/plugins/settings.ts).

## Example

```ts
import { defineExtension, defineSettings } from '@/core/plugins';

export const shoutPlugin = defineExtension({
  id: 'shout',
  name: 'Shout',
  description: 'Upper-cases what you send.',
  authors: ['you'],
  settings: defineSettings({
    suffix: { type: 'string', label: 'Suffix', default: '!' },
  }),
  start(ctx) {
    ctx.send.addTransform((draft) => ({
      ...draft,
      text: draft.text.toUpperCase() + ctx.settings.get('suffix'),
    }));
  },
});
```

Fields: `id` (kebab-case, never change it), `name`, `description`, `authors`, `tags?`, `settings?`,
`enabledByDefault?` (default off), `required?` (no off switch), `preview?` ("coming soon"),
`start(ctx)` (may be async), `stop?(ctx)`.

Add it to `BUILTIN_PLUGINS` in `src/core/plugins/builtin/index.ts` (no React) or `UI_PLUGINS` in
`src/ui/plugins/index.ts` (with components), and to the id list in `src/ui/plugins/plugins.test.ts`.

## API

| Call                                                    | What it does                                                               |
| ------------------------------------------------------- | -------------------------------------------------------------------------- |
| `ctx.commands.register(command)` / `.execute(id)`       | Palette command, optional keybind / run any command                        |
| `ctx.slash.register(command)`                           | A `/command` in the composer                                               |
| `ctx.send.addTransform(fn)`                             | Rewrite outgoing drafts                                                    |
| `ctx.send.addTypingGuard(fn)`                           | Return `false` to suppress your typing indicator for a chat                |
| `ctx.messages.addAccessory(id, C)`                      | Under a message body; props `{ message }`                                  |
| `ctx.messages.addDecoration(id, C)`                     | Next to the author name; props `{ message }`                               |
| `ctx.messages.addHoverAction(action)`                   | Button in the hover bar: `id, label, icon, onClick, visible?`              |
| `ctx.messages.reply(m)` / `react(m, emoji)` / `copy(m)` | Act on a given message                                                     |
| `ctx.menus.add(location, item)`                         | Context menu item: `id, label, icon?, danger?, onSelect, visible?`         |
| `ctx.headerBar.addButton(button)`                       | Chat header button: `id, label, icon, onClick, visible?`                   |
| `ctx.composer.addAccessory(id, C)`                      | Inside the composer; props `{ conversationId, descriptionId }`             |
| `ctx.statusBar.addItem(id, C)`                          | TUI layout status line                                                     |
| `ctx.settingsPanels.add({ id, title, component })`      | A page under Settings → From plugins                                       |
| `ctx.styles.inject(css, id?)`                           | CSS while the plugin runs (before the user's Custom CSS)                   |
| `ctx.notifications.addBooster(fn)`                      | Return a reason to notify like a mention, else `null`                      |
| `ctx.keys.addLayer(layer)`                              | See keys first; `onKey` returns `true` to consume                          |
| `ctx.conversations.get(id)` / `isDirect(id)`            | Read a conversation                                                        |
| `ctx.backend.kind` / `status()` / `sendText(id, text)`  | Send through the normal pipeline                                           |
| `ctx.backend.onMessage((m, { live }) => …)`             | Each new message once; `live` is false for those caught up at startup      |
| `ctx.stores`                                            | `getState` / `subscribe` for every store. Read-only by type: do not mutate |
| `ctx.settings.get / set / all / subscribe`              | This plugin's settings                                                     |
| `ctx.state(initial)`                                    | `get / set / subscribe` value; use `usePluginState` in components          |
| `ctx.toast(message, kind?)`                             | `info` (default), `success`, `error`                                       |
| `ctx.log.info / warn / error`                           | Console, prefixed with the plugin id                                       |
| `ctx.onDispose(fn)`                                     | Your own cleanup (timers, listeners, store subscriptions)                  |
| `ctx.pluginId`                                          | The id                                                                     |

Every registration returns a function that removes it early.

### Settings

`defineSettings` takes fields of type `boolean`, `string` (`placeholder?`, `multiline?`, `maxLength?`),
`number` (`min?`, `max?`, `step?`) and `select` (`options: { value, label }[]`), each with `label`,
`default`, `description?` and `hidden?`. The settings form is generated from them. Changing a setting
does not restart the plugin, so read it when you use it.

### Commands

`{ id, title, category?, keybind?, enabled?, run, allowInInputs?, hidden? }`. Prefix `id` with your
plugin id. Keybinds look like `Mod+Alt+H`; one already used by a built-in command never fires. Built-in
ids are `CoreCommand`, `NavCommand` and `MessageCommand` from `@/core/commands`.

### Slash commands

`{ name, description, usage?, execute(args, { conversationId }) }` returns one of
`{ type: 'send', text, format? }`, `{ type: 'replace', text }`, `{ type: 'error', message }` or
`{ type: 'done' }`. `name` is lower-case without the slash and must be unused.

### Send transforms

A transform gets `{ conversationId, text, mentionIds, quote?, attachments, format? }` and returns a new
draft (or a promise) for the same conversation. `text` is raw Markdown with one U+FFFC per mention, in
`mentionIds` order: keep them in step.

### Menus

| Location       | Target                        |
| -------------- | ----------------------------- |
| `message`      | `Message`                     |
| `conversation` | `Conversation`                |
| `space`        | `{ spaceId }`                 |
| `member`       | `{ contact, conversationId }` |

The hover bar does not exist on touch screens, so offer hover actions as menu items too.

### Key layers

`{ id, help?, onKey(stroke, ctx), dispose? }`. `stroke.token` is Vim notation (`j`, `G`, `<C-d>`).
`ctx.target` is `none`, `list`, `message`, `composer`, `input` or `other`; leave keys alone when
`ctx.overlay` is true. `KeySequencer` and `parseKeySequence` handle counts and sequences. Vim Mode
(`src/ui/plugins/vim/`) is the full example.

## When things fail

- `start` throwing, or `start`/`stop` taking over 3 seconds, marks the plugin failed and removes what it
  registered. Its card shows the error and **Retry**.
- A throwing component shows a small error chip; a throwing or hung (3 s) transform is skipped and the
  message still sends.
- Errors from commands, clicks and `visible` are reported on the card.
- Duplicate plugin, command or slash names, or a repeated item id within a plugin, are errors.

## Rules

- Use `--snowdrop-*` tokens and `data-snowdrop` hooks ([THEMING.md](THEMING.md)); no class names, raw
  colours or remote resources.
- Do not patch the DOM or modules. If an extension point is missing, add it.
- Return new objects; never mutate drafts or messages.
- Label icon-only buttons.
- Send data nowhere except through `ctx.backend`.
- Code in `src/core/` must not import React.
