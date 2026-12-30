# Writing a test that can't be flaky

A test's result must not depend on how fast the computer is. If one fails now and then, its cause gets fixed; it is
never tried again.

## In a window test (`crates/ui/tests`)

- **Never sleep before looking.** `app.find(…)` and its like answer only once everything pressed before has arrived, the
  window is laid out, and nothing is under way.
- **Time stands still** in the demo until the test lets it pass: `app.pass(Duration::from_secs(4))`. While a test waits for
  something, time passes in small steps.
- **Wait for what is to come**: `app.wait_until(…)`, or `app.until(…)` for anything else.
- **`a_while(&mut app)`** is only for what must _not_ happen.
- Code that takes several frames or a thread must say so: `each_frame`, or a `Working` guard. Delays go through the app's
  `Runtime`, never GTK's own timers.

## Elsewhere

- Without a window, `Runtime` or `#[tokio::test(start_paused = true)]` gives a clock that the test moves.
- With real threads and programs: wait for a sign (a message, a file, a counter), never for a time.
- A limit on how long something may take has to be far from both what is right and what the bug would give.

## What still runs in real time

Playing and recording media, the watcher of the configuration folder, GTK's own animations, and the tests of the real
program and daemon. They wait for results, with generous limits.

## What the tests do not show

- **They start the example program that is there.** `cargo test -p snowdrop-ui --test menus` does not build `demo` again:
  run `cargo build -p snowdrop-ui --examples` first, or the test looks at the program of before. `check.sh` builds all.
- **`/dev/shm` must let programs run**, for the journeys with the daemon. In a container it often does not (`noexec`).
- **A menu can leave the window** on a real desktop, and never does on the tests' display, which is no larger than the
  window. The same goes for tooltips, which lie over it.
- **A busy computer finds other faults.** Two in the player came out only with more programs running than there are
  cores. It is worth running the tests of media a few times that way after a change there.

To try the program on a desktop where there is none: `Xvfb`, `xfwm4`, `xfce4-panel` (it has a tray), `dunst` and
`gnome-keyring-daemon --unlock`, on a `dbus-daemon` and in a home folder of their own, with `xdotool` for the hands. The
account is the demo, or `scripts/fake-signal-cli` on the `PATH`.
