//! The page of the shortcuts: what each says, and what happens when one is changed.

use std::rc::Rc;

use indexmap::IndexMap;
use snowdrop_app::Snowdrop;
use snowdrop_core::commands::record::{
    bound_to, conflicts_by_command, keybind_problem, plan_reassign,
};
use snowdrop_core::commands::{Keybind, Registered};

/// Commands of the app itself.
const CORE: &str = "core";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The command.
    pub id: String,
    pub title: String,
    pub about: String,
    pub keys: Option<Keybind>,
    pub is_changed: bool,
    /// What other commands have the same keys, if any.
    pub clash: Option<String>,
}

/// Keys other commands have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    keys: String,
    owners: Vec<String>,
    /// As they are written, and the names of the commands.
    pub label: String,
    pub by: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Problem(&'static str),
    Taken(Taken),
}

fn titles(all: &[Rc<Registered>], ids: &[String]) -> String {
    let titles = ids.iter().map(|id| {
        let command = all.iter().find(|command| command.id == *id);
        command.map_or(id.as_str(), |command| command.title.as_str())
    });
    titles.collect::<Vec<_>>().join(", ")
}

/// The name of the plugin a command is from.
fn plugin(owner: &str) -> &str {
    let plugin = snowdrop_plugins::ALL.iter().find(|p| p.id == owner);
    plugin.map_or(owner, |plugin| plugin.name)
}

pub fn groups(app: &Snowdrop) -> Vec<Group> {
    let all = app.commands.all();
    let changed = app.stores.settings.get().keybinds.clone();
    let clashes = conflicts_by_command(&all, &changed);
    let mut groups: IndexMap<&str, Vec<Line>> = IndexMap::new();
    for command in all.iter().filter(|command| !command.hidden) {
        let is_core = command.owner == CORE;
        let other = if is_core { "Other" } else { "Plugins" };
        let own = changed.get(&command.id);
        let keys = own.map_or(command.keybind, |own| Some(own.as_str()));
        let from = (!is_core).then(|| format!("From {}", plugin(&command.owner)));
        let about = from.into_iter().chain(own.map(|_| "Changed".to_owned()));
        let clash = clashes.get(&command.id).map(|others| {
            let others = titles(&all, others);
            format!("Also used by {others}. Only the first one listed runs.")
        });
        let lines = groups.entry(command.category.unwrap_or(other));
        lines.or_default().push(Line {
            id: command.id.clone(),
            title: command.title.clone(),
            about: about.collect::<Vec<_>>().join(" · "),
            keys: keys.and_then(|keys| keys.parse().ok()),
            is_changed: own.is_some(),
            clash,
        });
    }
    let group = |(title, lines): (&str, Vec<Line>)| Group {
        title: title.to_owned(),
        lines,
    };
    groups.into_iter().map(group).collect()
}

/// Gives a command these keys; none takes them from it.
pub fn choose(app: &Snowdrop, id: &str, keys: &str) -> Result<(), Refused> {
    let Some(command) = app.commands.get(id) else {
        return Ok(());
    };
    if !keys.is_empty() {
        if let Some(problem) = keybind_problem(keys, &command) {
            return Err(Refused::Problem(problem));
        }
        let all = app.commands.all();
        let changed = app.stores.settings.get().keybinds.clone();
        // Taken by another: the user is asked before it loses them.
        let owners = bound_to(&all, &changed, keys, id);
        if !owners.is_empty() {
            let label = keys.parse::<Keybind>();
            return Err(Refused::Taken(Taken {
                label: label.map_or_else(|_| keys.to_owned(), |keys| keys.label()),
                by: titles(&all, &owners),
                keys: keys.to_owned(),
                owners,
            }));
        }
    }
    write(app, plan_reassign(&command, keys, &[]));
    Ok(())
}

/// Takes the keys from the commands that have them.
pub fn reassign(app: &Snowdrop, id: &str, taken: &Taken) {
    if let Some(command) = app.commands.get(id) {
        write(app, plan_reassign(&command, &taken.keys, &taken.owners));
    }
}

fn write(app: &Snowdrop, changes: Vec<(String, Option<String>)>) {
    app.stores.settings.update(|settings| {
        for (id, keys) in changes {
            settings.set_keybind(&id, keys.as_deref());
        }
    });
}
