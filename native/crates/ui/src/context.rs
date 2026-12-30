//! What every part of the window works with.

use std::cell::RefCell;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;
use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::Store;
use snowdrop_core::commands::key_layer::TextSurface;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::{Place, ToastKind};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::ConversationId;
use snowdrop_domain::numbers::Numbers;
use snowdrop_domain::time::DateFormat;
use snowdrop_player::Output;
use snowdrop_theme::zoom::effective_zoom;
use snowdrop_view::compose::{Microphone, PollDrafts, Staging, StickerShelf};
use snowdrop_view::emoji::Collection;
use snowdrop_view::menu::Choice;
use snowdrop_view::settings::connection::ConnectionEdits;
use snowdrop_view::settings::profile::ProfileEdits;
use snowdrop_view::setup::Setup;
use snowdrop_view::{Files, Overview, Portraits, Voices};

use crate::behind::Around;
use crate::chat::Composer;
use crate::layout::{Layout, Navigation};
use crate::window::ChooseFiles;
use crate::{behind, chat, drag, navigation, rail, sidebar, viewer, vim};

/// Cheap to clone. It holds no widget, so widgets may hold it.
#[derive(Clone)]
pub struct Context {
    pub app: Rc<Snowdrop>,
    pub overview: Rc<Overview>,
    pub dates: Rc<DateFormat>,
    pub numbers: Rc<Numbers>,
    /// How names are sorted.
    pub order: Rc<TitleOrder>,
    pub open_link: Rc<dyn Fn(&str)>,
    pub rail: rail::Handle,
    /// The list of chats.
    pub chats: sidebar::Handle,
    pub chat: chat::Handle,
    pub drag: drag::Handle,
    pub members: chat::MembersHandle,
    /// What is beside the messages of the open chat.
    pub side: Store<chat::Side>,
    pub layout: Store<Layout>,
    pub navigation: Store<Navigation>,
    pub left: navigation::Leaving,
    /// The chat behind a panel that is over it.
    pub behind_side: behind::Handle,
    pub viewer: viewer::Handle,
    pub files: Files,
    pub portraits: Portraits,
    pub voices: Voices,
    pub microphone: Rc<dyn Microphone>,
    /// The files that wait to be sent.
    pub staging: Staging,
    /// The polls that are half written.
    pub polls: PollDrafts,
    /// The installed sticker packs, as far as they are known.
    pub shelf: StickerShelf,
    pub own_emoji: Collection,
    /// What the user changed of their profile.
    pub profile: ProfileEdits,
    /// What the user chose to connect to, until it is applied.
    pub connection: ConnectionEdits,
    pub choose_files: Rc<ChooseFiles>,
    pub downloads: Rc<Path>,
    /// How far the export of the history is, while there is one.
    pub exporting: Store<Option<String>>,
    pub start_over: Rc<dyn Fn()>,
    pub sound: Output,
    /// The dialogs over the settings.
    pub over: crate::front::Handle,
    /// What lies over everything else.
    pub top: crate::settings::trial::Top,
    /// Plugins, and the user's own CSS and themes, are left out.
    pub is_safe: bool,
    /// The desktop asks for less motion.
    pub desktop_is_still: bool,
    /// There is a tray to keep running in.
    pub has_tray: bool,
}

impl fmt::Debug for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context").finish_non_exhaustive()
    }
}

impl Context {
    /// Runs a command, if there is one now.
    pub fn execute(&self, command: &str) {
        // It sees itself through, and reports its own failure.
        drop(self.app.commands.execute(command));
    }

    /// Does it, and goes on where the user does then.
    pub fn act(&self, action: &Action) {
        self.app.act(action.clone());
        if matches!(action, Action::Message(_, _, OnMessage::Reply)) {
            self.chat.focus_below();
        }
        if matches!(action, Action::OpenChatWith(_)) {
            self.go_on_in_chat();
        }
    }

    /// Gives the focus to the chat that was just opened, where the user wants it.
    pub fn go_on_in_chat(&self) {
        self.left.forget();
        let writes = {
            let settings = self.app.stores.settings.get();
            settings.behaviour.focus_composer_on_open && !self.prefers_messages()
        };
        if writes {
            self.chat.focus_below();
        } else if let Some(rows) = self.chat.rows() {
            rows.focus_list();
        }
    }

    /// With Vim's keys the user writes only when they say so.
    pub fn prefers_messages(&self) -> bool {
        vim::mode(self).is_some_and(|vim| vim.lands_on_messages())
    }

    pub fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        self.app.app().runtime.spawn(work).detach();
    }

    /// Connects, once there is something new to connect with. A failure is in the session, and
    /// the window shows it.
    pub fn connect(&self) {
        let app = Rc::clone(&self.app);
        self.spawn(async move {
            if let Err(error) = app.start().await {
                log::debug!("not connected: {:?}", error.kind);
            }
        });
    }

    /// There is something to do before there are chats: keys mean nothing for those then.
    pub fn is_setting_up(&self) -> bool {
        Setup::of(&self.app).is_some()
    }

    /// Has the user go on writing after something else in the chat.
    pub fn go_on_writing(&self) {
        match self.chat.rows() {
            Some(rows) if self.prefers_messages() => rows.focus_list(),
            _ => self.chat.focus_below(),
        }
    }

    /// Does what an entry of a menu is for.
    pub fn choose(&self, choice: &Choice) {
        match choice {
            Choice::Act(action) => self.act(action),
            Choice::Copy { text, what } => {
                let copied = gdk::Display::default().map(|d| d.clipboard().set_text(text));
                match copied {
                    Some(()) => self.app.tell(ToastKind::Success, format!("Copied {what}")),
                    None => log::error!("there is no display to copy to"),
                }
            }
            Choice::CountWords(text) => {
                let (words, characters) = snowdrop_plugins::count(text);
                let words = self.numbers.count(words, "word");
                let characters = self.numbers.count(characters, "character");
                let toast = format!("{words} · {characters}");
                self.app.tell(ToastKind::Info, toast);
            }
            Choice::PickFiles => {
                self.on_composer(Composer::pick_files);
            }
            Choice::WritePoll => {
                self.on_composer(Composer::write_poll);
            }
            Choice::RecordVoice => {
                self.on_composer(Composer::record);
            }
            Choice::ShowGallery => self.side.update(|side| *side = chat::Side::Gallery),
            Choice::Own(_) => log::error!("an entry of a menu was left undone"),
            Choice::ShowProfile(who) => self.members.show_profile(who),
            Choice::PickReaction(message) => {
                if let Some(rows) = self.chat.rows() {
                    rows.pick_reaction(message);
                }
            }
        }
    }

    /// The text of the composer, if it is what has the focus, and whether an input method is
    /// putting something together there.
    pub fn writes_in(&self, focus: &gtk::Widget) -> Option<(Rc<dyn TextSurface>, bool)> {
        let found = RefCell::new(None);
        self.on_composer(|composer| {
            if composer.field() == focus {
                found.replace(Some((composer.surface(), composer.is_composing())));
            }
        });
        found.into_inner()
    }

    /// Does something with the composer of the open chat. Says whether there is one.
    pub fn on_composer(&self, act: impl Fn(&Composer)) -> bool {
        let below = self.chat.below();
        below.is_some_and(|below| below.on_composer(&act))
    }

    /// What a px of the design comes to on the screen. The look is scaled by itself; this is for
    /// what is placed or measured here.
    pub fn around(&self) -> Around {
        let settings = self.app.stores.settings.clone();
        Around {
            runtime: self.app.app().runtime.clone(),
            scale: Rc::new(move || scale(&settings.get())),
            chat: self.chat.clone(),
            chats: self.chats.clone(),
        }
    }

    pub fn scale(&self) -> f64 {
        scale(&self.app.stores.settings.get())
    }

    pub fn title(&self, chat: &ConversationId) -> String {
        let chats = self.app.stores.conversations.get();
        chats.get(chat).map(|c| c.title.clone()).unwrap_or_default()
    }

    /// Opens a chat in the place on show.
    pub fn open_chat(&self, chat: &ConversationId) {
        self.app
            .stores
            .ui
            .update(|ui| ui.select_conversation(chat, None));
        // Also when it was open already. From the drawer the focus goes there anyway.
        let is_beside = *self.navigation.get() != Navigation::Open;
        self.picked();
        if is_beside && self.prefers_messages() {
            self.go_on_in_chat();
        }
    }

    /// A chat was picked: where the chats are over it they go away.
    pub fn picked(&self) {
        let is_open = *self.navigation.get() == Navigation::Open;
        if is_open {
            self.navigation.update(|n| *n = Navigation::Picked);
        }
    }

    /// Closes what is beside the messages, or over them.
    pub fn close_side(&self) {
        if *self.side.get() == chat::Side::Nothing {
            let ui = &self.app.stores.ui;
            ui.update(|ui| ui.set_member_list_open(false));
        } else {
            self.side.update(|side| *side = chat::Side::Nothing);
        }
    }

    pub fn go_to(&self, place: Place) {
        self.app.stores.ui.update(|ui| ui.select_place(place));
    }

    /// Connects again after a failure.
    pub fn retry(&self) {
        let app = Rc::clone(&self.app);
        let retry = async move {
            if let Err(error) = app.start().await {
                log::warn!("connecting failed: {error}");
            }
        };
        self.app.app().runtime.spawn(retry).detach();
    }
}

/// See [`Context::scale`].
pub fn scale(settings: &Settings) -> f64 {
    effective_zoom(settings.appearance.zoom)
}
