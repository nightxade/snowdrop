//! /shrug, /tableflip, /unflip, /me and /spoiler.

use snowdrop_core::Store;
use snowdrop_core::stores::settings::Settings;
use snowdrop_domain::markdown::escape;

use crate::{Host, Plugin, Running, Said, Slash};

pub static PLUGIN: Plugin = Plugin {
    id: "slash-basics",
    name: "Slash Basics",
    description: "Adds /shrug, /tableflip, /unflip, /me and /spoiler.",
    tags: &["fun", "composer"],
    is_on_at_first: true,
    settings: &[],
    start,
};

const FACES: [(&str, &str, &str); 3] = [
    (
        "shrug",
        "Appends ¯\\_(ツ)_/¯ to your message.",
        "¯\\_(ツ)_/¯",
    ),
    (
        "tableflip",
        "Appends (╯°□°)╯︵ ┻━┻ to your message.",
        "(╯°□°)╯︵ ┻━┻",
    ),
    (
        "unflip",
        "Appends ┬─┬ノ( º _ ºノ) to your message.",
        "┬─┬ノ( º _ ºノ)",
    ),
];

/// What the user typed, in a text that is read as Markdown: if that is not what they have set, it
/// is to stay as typed.
fn typed(settings: &Store<Settings>, text: &str) -> String {
    if settings.get().behaviour.markdown {
        text.to_owned()
    } else {
        escape(text)
    }
}

fn start(host: &Host) -> Running {
    let settings = &host.stores.settings;
    let mut all: Vec<Slash> = Vec::new();
    for (name, description, face) in FACES {
        let settings = settings.clone();
        all.push(Slash {
            name,
            description,
            usage: "[message]",
            from: PLUGIN.name,
            run: Box::new(move |text| {
                let face = escape(face);
                Said::Send(if text.is_empty() {
                    face
                } else {
                    format!("{} {face}", typed(&settings, text))
                })
            }),
        });
    }
    let (with, session) = (settings.clone(), host.stores.session.clone());
    all.push(Slash {
        name: "me",
        description: "Sends an action in italics.",
        usage: "<action>",
        from: PLUGIN.name,
        run: Box::new(move |text| {
            if text.is_empty() {
                return Said::Wrong("Usage: /me <action>");
            }
            let session = session.get();
            let name = session.me.as_ref().map(|me| escape(&me.name));
            let name = name.filter(|name| !name.is_empty());
            let name = name.map(|name| name + " ").unwrap_or_default();
            Said::Send(format!("_{name}{}_", typed(&with, text)))
        }),
    });
    let with = settings.clone();
    all.push(Slash {
        name: "spoiler",
        description: "Sends your message as a spoiler.",
        usage: "<message>",
        from: PLUGIN.name,
        run: Box::new(move |text| {
            if text.is_empty() {
                Said::Wrong("Usage: /spoiler <message>")
            } else {
                Said::Send(format!("||{}||", typed(&with, text)))
            }
        }),
    });
    let added = all.into_iter().map(|command| host.slots.slash.add(command));
    added.map(|entry| Box::new(entry) as _).collect()
}
