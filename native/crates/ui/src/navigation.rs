//! The commands that go from chat to chat. They need the list as it is shown.

use snowdrop_core::commands::{Command, DuplicateCommand, core_ids as ids, default_keybind};
use snowdrop_core::list::Entry;

use crate::context::Context;

/// Adds the commands, until the answer is dropped.
pub fn register(context: &Context) -> Result<Vec<Entry>, DuplicateCommand> {
    let add = |id: &'static str, title: &str, run: fn(&Context)| {
        let with = context.clone();
        let command = Command {
            category: Some("Navigation"),
            keybind: default_keybind(id),
            allow_in_inputs: true,
            ..Command::new(id, title, move || run(&with))
        };
        context.app.commands.register(command, "core")
    };
    Ok(vec![
        add(ids::PREV_CONVERSATION, "Previous conversation", |c| {
            step(c, false);
        })?,
        add(ids::NEXT_CONVERSATION, "Next conversation", |c| {
            step(c, true);
        })?,
        add(ids::PREV_UNREAD, "Previous unread conversation", |c| {
            jump(c, false);
        })?,
        add(ids::NEXT_UNREAD, "Next unread conversation", |c| {
            jump(c, true);
        })?,
    ])
}

fn step(context: &Context, forward: bool) {
    if let Some(chat) = context.overview.next_in_list(forward) {
        context.open_chat(&chat);
    }
}

fn jump(context: &Context, forward: bool) {
    if let Some((place, chat)) = context.overview.next_unread(forward) {
        let ui = &context.app.stores.ui;
        ui.update(|ui| ui.select_conversation(&chat, Some(place)));
    }
}
