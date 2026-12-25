# Working on Snowdrop

A desktop client for Signal: React and TypeScript in a Tauri shell. Read [docs/agents/README.md](docs/agents/README.md)
first: it says which notes to read for what you are changing.

## Never

- Never link a real account or contact Signal's servers. Tests use the demo backend or a fake one.
- Never use, copy or ask for real Signal data. Made-up data only, with 555 phone numbers. Never log personal data.
- Never force-push, rewrite pushed history, publish a release or change repository settings without the user's clear yes.
- Never add a feature, confirmation or hidden behaviour nobody asked for. Point it out instead.
- Never paste code from Signal's apps or signal-cli.
- This repository is public: nothing personal in code, commits or docs.

## How to work

- **Test first.** See the test fail for the right reason, then fix. A flaky test gets its cause fixed, never a retry.
- For anything about focus, timing, scrolling or real input, write a journey (`journeys/`): it runs in WebKitGTK, the
  engine of the desktop app.
- Check claims against the source, and say plainly what was not tested.
- Keep general docs short; detail for agents goes in `docs/agents/`.

## Before every push

1. Run `scripts/check.sh` and read its result. Only then commit, as a separate step.
2. Push to `main`; no pull request needed. If `main` has moved, rebase onto it and run the checks again.
3. GitHub Actions then runs the same checks. Look at the result: if it fails, fixing it comes first.

## In a cloud session

- Run `scripts/check.sh` in the background: it outlasts the command time limit.
- Push work you want to keep. An idle machine can be thrown away.
- `scripts/cloud/setup.sh` prepares the machine. The cloud keeps its own copy, so tell the user when you change it.
- No release builds here.
