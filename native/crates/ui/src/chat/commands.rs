//! The commands about the open chat and its messages.

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::commands::{
    Command, DuplicateCommand, core_ids as ids, default_keybind, message_ids as message,
    navigation_ids as navigation,
};
use snowdrop_core::list::Entry;
use snowdrop_list::Align;
use snowdrop_view::Stroke;
use snowdrop_view::compose::{Stepped, Toward, step_edit, step_reply};

use super::{By, Composer, Rows, Side, To};
use crate::context::Context;
use crate::popover;

/// Adds them, until the answer is dropped.
pub fn register(context: &Context, window: &gtk::Window) -> Result<Vec<Entry>, DuplicateCommand> {
    let commands = &context.app.commands;
    let about = about_the_chat(context).into_iter();
    let stepping = stepping(context, window).into_iter();
    let going = going(context).into_iter();
    let all = about.chain(stepping).chain(going).chain(hidden(context));
    all.map(|command| commands.register(command, "core"))
        .collect()
}

/// With its own keys, which work while something is typed, too.
fn command(
    context: &Context,
    (id, title): (&'static str, &'static str),
    category: &'static str,
    run: impl Fn(&Context) + 'static,
) -> Command {
    let (with, stores) = (context.clone(), context.app.stores.clone());
    let keybind = default_keybind(id);
    Command {
        category: Some(category),
        allow_in_inputs: keybind.is_some(),
        keybind,
        ..Command::new(id, title, move || run(&with))
    }
    .when(move || stores.ui.get().selected().is_some())
}

fn about_the_chat(context: &Context) -> Vec<Command> {
    let command = |of, run: fn(&Context)| command(context, of, "Conversation", run);
    let stores = context.app.stores.clone();
    let is_read = move || {
        let ui = stores.ui.get();
        let Some(chat) = ui.selected() else {
            return false;
        };
        let unread = stores.conversations.get().unread(chat);
        let local = stores.local.get();
        let marked = local.conversation(chat).is_some_and(|c| c.marked_unread);
        !marked && unread.count == 0 && unread.mentions == 0
    };
    let mark = (navigation::MARK_UNREAD, "Mark conversation as unread");
    let mark = command(mark, |context| {
        let chat = context.app.stores.ui.get().selected().cloned();
        if let Some(chat) = chat {
            context.app.act(Action::MarkUnread(chat));
        }
    });
    let open_search = (navigation::OPEN_SEARCH, "Open search in conversation");
    let open_search = command(open_search, |context| {
        context.side.update(|side| *side = Side::Search);
    });
    vec![
        command((ids::JUMP_TO_PRESENT, "Jump to latest"), |context| {
            on_rows(context, |rows| rows.go_to_latest());
        }),
        command(
            (ids::RECORD_VOICE_NOTE, "Record a voice message"),
            |context| {
                context.on_composer(Composer::record);
            },
        ),
        mark.when(is_read),
        command(
            (ids::SEARCH_CONVERSATION, "Search in conversation"),
            |context| {
                let side = &context.side;
                side.update(|side| *side = side.or_nothing(Side::Search));
            },
        ),
        Command {
            hidden: true,
            ..open_search
        },
        command(
            (navigation::TOGGLE_GALLERY, "Media, files & links"),
            |context| {
                let side = &context.side;
                side.update(|side| *side = side.or_nothing(Side::Gallery));
            },
        ),
    ]
}

/// An answer or an edit goes from message to message.
fn stepping(context: &Context, window: &gtk::Window) -> Vec<Command> {
    let reply = |of, toward| {
        command(context, of, "Messages", move |context| {
            reply(context, toward);
        })
    };
    let edit = |of, toward| {
        command(context, of, "Messages", move |context| {
            edit(context, toward);
        })
    };
    let all = [
        reply(
            (ids::QUICK_REPLY_OLDER, "Reply to the previous message"),
            Toward::Older,
        ),
        reply(
            (ids::QUICK_REPLY_NEWER, "Reply to the next message"),
            Toward::Newer,
        ),
        edit(
            (ids::QUICK_EDIT_OLDER, "Edit your previous message"),
            Toward::Older,
        ),
        edit(
            (ids::QUICK_EDIT_NEWER, "Edit your next message"),
            Toward::Newer,
        ),
    ];
    let with_chat = all.map(|command| {
        let (context, window) = (context.clone(), window.downgrade());
        command.when(move || {
            let window = window.upgrade();
            window.is_some_and(|window| is_in_chat(&context, &window))
        })
    });
    with_chat.into()
}

/// The keyboard is on the messages or in the composer, and nothing else wants its keys.
fn is_in_chat(context: &Context, window: &gtk::Window) -> bool {
    let is_covered = context.app.stores.ui.get().modal().is_some()
        || context.viewer.is_open()
        || popover::is_any_open(window);
    let (Some(rows), Some(below)) = (context.chat.rows(), context.chat.below()) else {
        return false;
    };
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    let is_here = rows.has_focus() || focus.is_some_and(|focus| below.contains(&focus));
    !is_covered && is_here && !below.is_recording()
}

fn reply(context: &Context, toward: Toward) {
    let chat = context.app.stores.ui.get().selected().cloned();
    let (Some(chat), Some(rows)) = (chat, context.chat.rows()) else {
        return;
    };
    match step_reply(&context.app, &chat, toward) {
        Stepped::To(id) => {
            context.chat.focus_below();
            rows.show(&id);
        }
        Stepped::AtOldest => rows.load_older(),
        Stepped::Past | Stepped::Nowhere => {}
    }
}

fn edit(context: &Context, toward: Toward) {
    let chat = context.app.stores.ui.get().selected().cloned();
    let (Some(chat), Some(rows)) = (chat, context.chat.rows()) else {
        return;
    };
    let was_in_editor = rows.is_editing();
    match step_edit(&context.app, &chat, toward) {
        Stepped::To(id) => rows.show(&id),
        Stepped::Past if was_in_editor => context.go_on_writing(),
        Stepped::Past | Stepped::AtOldest | Stepped::Nowhere => {}
    }
}

fn going(context: &Context) -> Vec<Command> {
    let command = |of, run: fn(&Context)| command(context, of, "Navigation", run);
    let latest = (navigation::FOCUS_LATEST_MESSAGE, "Focus the latest message");
    let latest = command(latest, |context| {
        on_rows(context, |rows| rows.step_to(To::Last));
    });
    vec![
        command(
            (navigation::FOCUS_COMPOSER, "Focus the message composer"),
            |context| context.chat.focus_below(),
        ),
        command(
            (navigation::FOCUS_MESSAGES, "Focus the message list"),
            |context| on_rows(context, |rows| rows.focus_list()),
        ),
        Command {
            hidden: true,
            ..latest
        },
    ]
}

/// For sets of keys that have others of their own. They are about the message that has the focus,
/// which nothing that is chosen from a list can say.
fn hidden(context: &Context) -> Vec<Command> {
    let on = |of, run: fn(&dyn Rows)| {
        command(context, of, "Messages", move |context| {
            on_rows(context, run);
        })
    };
    let stroke = |of, stroke: Stroke| {
        command(context, of, "Messages", move |context| {
            on_message(context, stroke);
        })
    };
    let all = [
        on((message::NEXT, "Next message"), |rows| {
            rows.step_to(To::Next);
        }),
        on((message::PREV, "Previous message"), |rows| {
            rows.step_to(To::Previous);
        }),
        on((message::FIRST, "First message"), |rows| {
            rows.step_to(To::First);
        }),
        on((message::LAST, "Latest message"), |rows| {
            rows.step_to(To::Last);
        }),
        on(
            (message::HALF_PAGE_DOWN, "Scroll half a page down"),
            |rows| {
                rows.scroll(By::HalfPage, true);
            },
        ),
        on((message::HALF_PAGE_UP, "Scroll half a page up"), |rows| {
            rows.scroll(By::HalfPage, false);
        }),
        on((message::LINE_DOWN, "Scroll one line down"), |rows| {
            rows.scroll(By::Line, true);
        }),
        on((message::LINE_UP, "Scroll one line up"), |rows| {
            rows.scroll(By::Line, false);
        }),
        on((message::CENTER, "Centre focused message"), |rows| {
            rows.place(Align::Center);
        }),
        on(
            (message::TO_TOP, "Scroll focused message to the top"),
            |rows| {
                rows.place(Align::Start(0.0));
            },
        ),
        on(
            (message::TO_BOTTOM, "Scroll focused message to the bottom"),
            |rows| {
                rows.place(Align::End);
            },
        ),
        on(
            (message::OPEN, "Open focused message’s attachment or quote"),
            |rows| {
                if let Some(id) = rows.at_hand() {
                    rows.open(&id);
                }
            },
        ),
        stroke((message::REPLY, "Reply to focused message"), Stroke::Reply),
        stroke(
            (message::FORWARD, "Forward focused message"),
            Stroke::Forward,
        ),
        stroke((message::EDIT, "Edit focused message"), Stroke::Edit),
        stroke((message::REACT, "React to focused message"), Stroke::React),
        stroke(
            (message::COPY_TEXT, "Copy focused message text"),
            Stroke::CopyText,
        ),
        stroke(
            (message::COPY_MARKDOWN, "Copy focused message as Markdown"),
            Stroke::CopyMarkdown,
        ),
        stroke((message::DELETE, "Delete focused message"), Stroke::Delete),
        stroke((message::PIN, "Pin or unpin focused message"), Stroke::Pin),
    ];
    all.map(|command| Command {
        hidden: true,
        ..command
    })
    .into()
}

fn on_rows(context: &Context, run: impl Fn(&dyn Rows)) {
    if let Some(rows) = context.chat.rows() {
        run(&*rows);
    }
}

fn on_message(context: &Context, stroke: Stroke) {
    let id = context.chat.rows().and_then(|rows| rows.at_hand());
    let chat = context.app.stores.ui.get().selected().cloned();
    let choice = chat
        .zip(id)
        .and_then(|(chat, id)| stroke.choice(&context.app, &chat, &id));
    if let Some(choice) = choice {
        context.choose(&choice);
    }
}
