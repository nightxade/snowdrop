//! What the user noted about someone, beside their name.

use snowdrop_domain::text::{graphemes, trim};

use crate::{Badge, Host, Kind, Plugin, Running, Setting};

pub static PLUGIN: Plugin = Plugin {
    id: "note-badge",
    name: "Pronoun & Notes Badge",
    description: "Shows the first line of your private note about someone (pronouns, a nickname, how you know them) next to their name.",
    tags: &["appearance", "messages"],
    is_on_at_first: false,
    settings: &[
        Setting::new(
            "maxLength",
            "Badge length",
            Kind::Number {
                default: 20.0,
                least: 6.0,
                most: 40.0,
                step: 1.0,
            },
        )
        .about("Longer first lines are cut off; hover to read the whole note."),
        Setting::new(
            "style",
            "Style",
            Kind::Choice {
                default: "pill",
                options: &[("pill", "Outlined pill"), ("text", "Plain italic text")],
            },
        ),
        Setting::new("showOwn", "Show on my own messages", Kind::Flag(false)),
    ],
    start,
};

fn start(host: &Host) -> Running {
    let (stores, settings) = (host.stores.clone(), host.settings.clone());
    let badge = host.slots.badges.add(Box::new(move |message| {
        let author = &message.author_id;
        let is_own = stores.session.get().self_id() == Some(author);
        if is_own && !settings.flag("showOwn") {
            return None;
        }
        let local = stores.local.get();
        let whole = trim(local.note(author));
        (!whole.is_empty()).then(|| Badge::Note {
            text: first_line(whole, settings.number("maxLength")),
            whole: whole.to_owned(),
            is_pill: settings.choice("style") == "pill",
        })
    }));
    vec![Box::new(badge)]
}

/// The first line that says something, with no more than `most` characters.
pub fn first_line(note: &str, most: f64) -> String {
    let line = note.split('\n').map(trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small number of characters"
    )]
    let most = most as usize;
    if graphemes(line).count() <= most {
        return line.to_owned();
    }
    let cut: String = graphemes(line).take(most.saturating_sub(1)).collect();
    cut + "…"
}
