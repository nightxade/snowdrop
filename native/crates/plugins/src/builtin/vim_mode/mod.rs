//! Vim mode: the app and its composers by Vim's keys.

mod controller;
mod keymap;

use snowdrop_core::records::Json;

pub use controller::{Shown, VimMode};

use crate::{Host, Kind, Plugin, Running, Setting};

pub static PLUGIN: Plugin = Plugin {
    id: "vim-mode",
    name: "Vim Mode",
    description: "Vim’s keys: j/k through messages, J/K through conversations, and, as an option, Normal/Insert/Visual modes in the composer.",
    tags: &["keyboard", "accessibility"],
    is_on_at_first: false,
    settings: &[
        Setting::new("navigation", "Navigation keys", Kind::Flag(true))
            .about("j/k, gg/G, J/K, ]u, gt and message actions when you aren’t typing."),
        Setting::new("composer", "Modal editing in the composer", Kind::Flag(false))
            .about("Normal, Insert and Visual modes in the message box."),
        Setting::new("startInInsert", "Start the composer in Insert mode", Kind::Flag(true))
            .about("Type straight away; Esc switches to Normal mode."),
        Setting::new(
            "leader",
            "Leader key",
            Kind::Choice {
                default: " ",
                options: &[
                    (" ", "Space"),
                    (",", "Comma (,)"),
                    ("\\", "Backslash (\\)"),
                    (";", "Semicolon (;)"),
                ],
            },
        )
        .about(
            "Press it, then s for settings, k switcher, n notifications, p plugins. In the composer’s Normal mode, a leader of ; or , gives up that key’s repeat-find.",
        ),
        Setting::new(
            "timeout",
            "Key sequence timeout (ms)",
            Kind::Number { default: 1000.0, least: 300.0, most: 3000.0, step: 100.0 },
        )
        .about("How long to wait for the next key of gg, ]u, the leader…"),
        Setting::new("introShown", "Intro toast shown", Kind::Flag(false)).hidden(),
    ],
    start,
};

/// Ends it when it is dropped.
struct Stops(VimMode);

impl Drop for Stops {
    fn drop(&mut self) {
        self.0.stop();
    }
}

fn start(host: &Host) -> Running {
    let vim = VimMode::new(host);
    let follows = vim.clone();
    let own = host.settings.clone();
    let of = own.plugin;
    let settings = own.store.watch(
        move |settings| settings.plugins.get(of).map(|entry| entry.settings.clone()),
        move |_| follows.follow_settings(),
    );
    let greets = host.clone();
    // Later: the settings that switched it on are still being gone through.
    let greeting = host.runtime.spawn(async move {
        if !greets.settings.flag("introShown") {
            let has_modes = greets.settings.flag("composer");
            let escape = if has_modes {
                "Esc for Normal mode, "
            } else {
                ""
            };
            greets.toast(format!("Vim mode on — {escape}? for keys"));
            greets.settings.set("introShown", Json::Bool(true));
        }
    });
    vec![
        Box::new(host.slots.keys.add(vim.clone())),
        Box::new(host.slots.vim.add(vim.clone())),
        Box::new(settings),
        Box::new(greeting),
        Box::new(Stops(vim)),
    ]
}
