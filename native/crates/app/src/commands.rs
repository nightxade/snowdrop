//! The commands that need nothing of the window. Those that need to know what is on screen, or
//! where the focus is, are added by the window under their own ids.

use snowdrop_core::commands::{
    Command, Commands, DuplicateCommand, ZOOM_IN_ALIASES, core_ids as core, default_keybind,
    navigation_ids as navigation,
};
use snowdrop_core::services::Stores;
use snowdrop_core::services::read_state::ReadState;
use snowdrop_core::stores::settings_tiers::step_zoom_setting;
use snowdrop_core::stores::spaces::Spaces;
use snowdrop_core::stores::ui::{Modal, Place, Ui};
use snowdrop_core::stores::views::unread_conversations;
use snowdrop_core::{Runtime, Store};
use snowdrop_domain::ConversationId;
use snowdrop_theme::builtin_themes;
use snowdrop_theme::engine::Shell;
use snowdrop_theme::zoom::Direction;

const OWNER: &str = "core";

/// What the way out of the connection in use is called, in the settings and in the palette.
pub fn sign_out_label(kind: &str) -> &'static str {
    if kind == "mock" {
        "Leave demo…"
    } else {
        "Sign out…"
    }
}

/// Goes to the next place on the rail, or the one before: Home, then every space in the order
/// shown, and round again.
fn step_place(stores: &Stores, spaces: &Store<Spaces>, forward: bool) {
    let mut order = vec![Place::Home];
    let ids = spaces.get();
    order.extend(ids.data().ordered_ids().cloned().map(Place::Space));
    drop(ids);
    let here = order.iter().position(|p| p == stores.ui.get().place());
    let step = if forward { 1 } else { order.len() - 1 };
    let next = order.swap_remove((here.unwrap_or(0) + step) % order.len());
    stores.ui.update(|ui| ui.select_place(next));
}

/// Marks every chat with something unread as read, in a space or not, muted and archived ones too,
/// as a space's own "Mark all as read" does.
pub fn mark_all_read(runtime: &Runtime, stores: &Stores, reads: &ReadState) {
    let chats = {
        let conversations = stores.conversations.get();
        let local = stores.local.get();
        let all = conversations.all().map(|chat| &chat.id);
        unread_conversations(&conversations, local.conversations(), all, true)
    };
    mark_read_now(runtime, stores, reads, chats);
}

/// The user asked for it: badges held back while catching up clear at once.
pub(crate) fn mark_read_now(
    runtime: &Runtime,
    stores: &Stores,
    reads: &ReadState,
    chats: Vec<ConversationId>,
) {
    stores
        .session
        .update(|s| s.release_held(chats.iter().cloned()));
    for chat in chats {
        let reads = reads.clone();
        let read = async move {
            if let Err(error) = reads.mark_read(&chat).await {
                log::error!("marking a chat as read failed: {error}");
            }
        };
        runtime.spawn(read).detach();
    }
}

struct Added<'a> {
    commands: &'a Commands,
    stores: &'a Stores,
}

impl Added<'_> {
    fn add(&self, command: Command) -> Result<(), DuplicateCommand> {
        // There as long as the app is.
        self.commands.register(command, OWNER)?.keep();
        Ok(())
    }

    /// Opens a dialog, also while typing.
    fn dialog(
        &self,
        id: &'static str,
        title: &str,
        category: &'static str,
        modal: Modal,
    ) -> Result<(), DuplicateCommand> {
        self.add(Command {
            allow_in_inputs: true,
            ..self.quiet_dialog(id, title, category, modal)
        })
    }

    fn quiet_dialog(&self, id: &str, title: &str, category: &'static str, modal: Modal) -> Command {
        let ui = self.stores.ui.clone();
        Command {
            category: Some(category),
            keybind: default_keybind(id),
            ..Command::new(id, title, move || {
                ui.update(|ui| ui.open_modal(modal.clone()));
            })
        }
    }
}

pub(crate) fn add_core_commands(
    commands: &Commands,
    stores: &Stores,
    spaces: &Store<Spaces>,
    reads: &ReadState,
    kind: &str,
) -> Result<(), DuplicateCommand> {
    let to = Added { commands, stores };
    let settings = |page: Option<&str>| Modal::Settings {
        page: page.map(str::to_owned),
    };
    let switcher = |query: Option<&str>| Modal::Switcher {
        query: query.map(str::to_owned),
    };
    to.dialog(
        core::QUICK_SWITCHER,
        "Open quick switcher",
        "Navigation",
        switcher(None),
    )?;
    to.dialog(
        core::SEARCH_ALL,
        "Search all chats",
        "Navigation",
        Modal::SearchAll,
    )?;
    to.dialog(
        core::NEW_MESSAGE,
        "New message",
        "Navigation",
        Modal::NewMessage,
    )?;
    let ui = stores.ui.clone();
    to.add(Command {
        category: Some("View"),
        keybind: default_keybind(core::TOGGLE_MEMBER_LIST),
        allow_in_inputs: true,
        ..Command::new(core::TOGGLE_MEMBER_LIST, "Toggle member list", move || {
            ui.update(Ui::toggle_member_list);
        })
    })?;
    to.dialog(core::OPEN_SETTINGS, "Open settings", "App", settings(None))?;
    to.dialog(
        core::SHORTCUT_HELP,
        "Keyboard shortcuts",
        "App",
        Modal::Shortcuts,
    )?;
    add_zoom(&to)?;
    to.dialog(
        navigation::COMMAND_PALETTE,
        "Open command palette",
        "Navigation",
        switcher(Some(">")),
    )?;
    for (id, title, forward) in [
        (navigation::NEXT_SPACE, "Next space", true),
        (navigation::PREV_SPACE, "Previous space", false),
    ] {
        let (stores, spaces) = (stores.clone(), spaces.clone());
        to.add(Command {
            category: Some("Spaces"),
            ..Command::new(id, title, move || step_place(&stores, &spaces, forward))
        })?;
    }
    to.add(to.quiet_dialog(
        "core.createSpace",
        "Create a space",
        "Spaces",
        Modal::CreateSpace { chats: Vec::new() },
    ))?;
    to.add(to.quiet_dialog("core.signOut", sign_out_label(kind), "App", Modal::SignOut))?;
    add_switches(&to)?;
    for (page, title) in [
        ("plugins", "Open plugins"),
        ("themes", "Open themes"),
        ("appearance", "Open appearance settings"),
        ("keybinds", "Edit keyboard shortcuts"),
    ] {
        let id = format!("core.settings.{page}");
        to.add(to.quiet_dialog(&id, title, "App", settings(Some(page))))?;
    }
    add_themes(&to)?;
    to.add(mark_read(stores, reads))
}

fn add_zoom(to: &Added<'_>) -> Result<(), DuplicateCommand> {
    for (id, title, direction) in [
        (core::ZOOM_IN, "Zoom in", Some(Direction::In)),
        (core::ZOOM_OUT, "Zoom out", Some(Direction::Out)),
        (core::ZOOM_RESET, "Reset zoom to 100%", None),
    ] {
        let (settings, ui) = (to.stores.settings.clone(), to.stores.ui.clone());
        to.add(Command {
            category: Some("View"),
            keybind: default_keybind(id),
            aliases: if id == core::ZOOM_IN {
                &ZOOM_IN_ALIASES
            } else {
                &[]
            },
            allow_in_inputs: true,
            global: true,
            ..Command::new(id, title, move || {
                step_zoom_setting(&settings, &ui, direction);
            })
        })?;
    }
    Ok(())
}

fn add_switches(to: &Added<'_>) -> Result<(), DuplicateCommand> {
    let settings = to.stores.settings.clone();
    to.add(Command {
        category: Some("View"),
        ..Command::new("core.toggleTuiShell", "Toggle TUI layout", move || {
            settings.update(|s| {
                s.appearance.shell = match s.appearance.shell {
                    Shell::Tui => Shell::Standard,
                    Shell::Standard => Shell::Tui,
                };
            });
        })
    })?;
    let settings = to.stores.settings.clone();
    to.add(Command {
        category: Some("App"),
        ..Command::new(
            "core.toggleNotifications",
            "Toggle desktop notifications",
            move || settings.update(|s| s.notifications.enabled = !s.notifications.enabled),
        )
    })
}

/// One for each built-in theme, so that ">dark" finds them.
fn add_themes(to: &Added<'_>) -> Result<(), DuplicateCommand> {
    for theme in builtin_themes() {
        let (settings, shown) = (to.stores.settings.clone(), to.stores.settings.clone());
        let (wanted, id) = (theme.id.clone(), theme.id.clone());
        let title = format!("Theme: {}, {}", theme.name, theme.kind.name());
        let pick = Command::new(format!("core.theme.{}", theme.id), title, move || {
            settings.update(|s| s.appearance.theme_id.clone_from(&wanted));
        });
        to.add(Command {
            category: Some("Theme"),
            ..pick.when(move || shown.get().appearance.theme_id != id)
        })?;
    }
    Ok(())
}

fn mark_read(stores: &Stores, reads: &ReadState) -> Command {
    fn open(stores: &Stores) -> Option<ConversationId> {
        stores.ui.get().selected().cloned()
    }
    let (at, to, reads) = (stores.clone(), stores.clone(), reads.clone());
    let read = Command::slow(core::MARK_READ, "Mark conversation as read", move || {
        let chat = open(&to);
        if let Some(chat) = &chat {
            to.session.update(|s| s.release_held([chat.clone()]));
        }
        let reads = reads.clone();
        async move {
            if let Some(chat) = chat {
                reads.mark_read(&chat).await?;
            }
            Ok(())
        }
    });
    Command {
        category: Some("Conversation"),
        keybind: default_keybind(core::MARK_READ),
        ..read.when(move || open(&at).is_some())
    }
}
