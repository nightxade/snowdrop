//! "3m ago" beside a name.

use crate::{Badge, Host, Kind, Plugin, Running, Setting};

pub static PLUGIN: Plugin = Plugin {
    id: "relative-timestamps",
    name: "Relative Timestamps",
    description: "Shows “3m ago” next to names, with the exact time on hover. Updates every minute.",
    tags: &["appearance", "messages"],
    is_on_at_first: false,
    settings: &[Setting::new(
        "mode",
        "Display",
        Kind::Choice {
            default: "relative",
            options: &[
                ("relative", "Relative only"),
                ("both", "Relative and absolute"),
            ],
        },
    )
    .about("Relative only replaces the clock time next to names; both keeps it.")],
    start,
};

fn start(host: &Host) -> Running {
    let settings = host.settings.clone();
    let badge = host.slots.badges.add(Box::new(move |_| {
        let replaces_time = settings.choice("mode") == "relative";
        Some(Badge::Ago { replaces_time })
    }));
    vec![Box::new(badge)]
}
