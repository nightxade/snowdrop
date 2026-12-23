# Notes for agents working on the code

| File                                                     | What it holds, and when to read it                                                       |
| -------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| [ARCHITECTURE.md](ARCHITECTURE.md)                       | Principles, conventions, layers, data flow, adapters, tests, journeys. Read first        |
| [DECISIONS.md](DECISIONS.md)                             | User-visible rules and their tests. Read the area you are changing                       |
| [ENCRYPTION.md](ENCRYPTION.md)                           | Keys, vault, web cache, erase and sign-out contract. Before touching storage             |
| [DESKTOP.md](DESKTOP.md)                                 | Rust shell: signal-cli install and resolution, events, logs, tray, notifications, media  |
| [SIGNAL_CLI.md](SIGNAL_CLI.md)                           | Adapter behaviour, patched features, safety numbers. Before touching the signal-cli code |
| [PLUGINS.md](PLUGINS.md)                                 | Plugin runtime lifecycle and error handling. Before changing `core/plugins`              |
| [THEMING.md](THEMING.md)                                 | Theme engine, contrast, sanitiser, TUI shell. Before changing themes or CSS              |
| [KEYBOARD.md](KEYBOARD.md)                               | Where keybinds live and what to update with them                                         |
| [PLAN.md](PLAN.md)                                       | What is still open                                                                       |
| [signal-cli patches](../../patches/signal-cli/README.md) | What each patch does, building, version gates                                            |

Rule numbers in DECISIONS.md are cited by code and commits: never renumber. Keep these files to what
is true now; history is in git.

People's documentation is one level up; keep it short and free of internals.
