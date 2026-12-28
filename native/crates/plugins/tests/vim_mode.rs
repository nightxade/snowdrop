//! Vim's keys in the app and in its composers, as in the TypeScript.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::Emitter;
use snowdrop_core::commands::key_layer::{FocusTarget, KeyContext, TextSelection, TextSurface};
use snowdrop_core::commands::{Command, Commands, KeyPress, key_token};
use snowdrop_core::records::Json;
use snowdrop_core::services::Stores;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::ConversationId;
use snowdrop_plugins::{Plugins, Shown, Slots, VimMode};
use snowdrop_vim::Mode;

const ID: &str = "vim-mode";
const COMPOSER: &str = "core.focusComposer";
const MESSAGES: &str = "core.focusMessages";
const SETTINGS: &str = "core.openSettings";
const NEXT: &str = "core.nextConversation";
const PREVIOUS: &str = "core.prevConversation";

/// A field without a window.
#[derive(Default)]
struct Field {
    now: RefCell<TextSelection>,
    log: RefCell<Vec<String>>,
    suggests: RefCell<Option<bool>>,
}

impl TextSurface for Field {
    fn id(&self) -> String {
        "direct:ana".to_owned()
    }

    fn read(&self) -> TextSelection {
        self.now.borrow().clone()
    }

    fn write(&self, next: &TextSelection) {
        next.clone_into(&mut self.now.borrow_mut());
    }

    fn submit(&self) {
        self.log.borrow_mut().push("submit".to_owned());
        self.now.take();
    }

    fn leave(&self) {
        self.log.borrow_mut().push("leave".to_owned());
    }

    fn copy(&self, text: &str) {
        self.log.borrow_mut().push(format!("copy {text}"));
    }

    fn set_suggestions_enabled(&self, enabled: bool) {
        self.suggests.replace(Some(enabled));
    }
}

struct Here {
    time: RefCell<TestRuntime>,
    stores: Stores,
    slots: Slots,
    plugins: Option<Plugins>,
    ran: Rc<RefCell<Vec<String>>>,
    /// Gets the focus when the composer is to have it.
    focuses: Rc<RefCell<Option<Rc<Field>>>>,
    _entries: Vec<snowdrop_core::list::Entry>,
}

impl Here {
    /// The composer is edited by Vim's keys, too, which the user has to ask for.
    fn new(settings: &[(&str, Json)]) -> Self {
        let composer = [("composer", Json::Bool(true))];
        Self::with(&[&composer, settings].concat(), true)
    }

    /// Commands like the app's, which only say that they ran.
    fn with(settings: &[(&str, Json)], has_chat: bool) -> Self {
        let time = TestRuntime::starting_at(1_790_727_600_000);
        let runtime = time.runtime.clone();
        let (stores, slots) = (Stores::default(), Slots::default());
        let commands = Commands::new(runtime.clone());
        let ran: Rc<RefCell<Vec<String>>> = Rc::default();
        let focuses: Rc<RefCell<Option<Rc<Field>>>> = Rc::default();
        let mut entries = Vec::new();
        for id in [
            COMPOSER,
            MESSAGES,
            SETTINGS,
            NEXT,
            PREVIOUS,
            "core.focusLatestMessage",
            "chat.message.next",
            "chat.message.reply",
        ] {
            let (ran, wait) = (Rc::clone(&ran), runtime.clone());
            let (focuses, vims) = (Rc::clone(&focuses), slots.clone());
            let command = Command::slow(id, id, move || {
                let (ran, wait) = (Rc::clone(&ran), wait.clone());
                ran.borrow_mut().push(format!("start {id}"));
                if let Some(field) = focuses.borrow().as_ref().filter(|_| id == COMPOSER) {
                    vims.vim.all()[0].focused(&(Rc::clone(field) as _));
                }
                async move {
                    wait.sleep(Duration::from_millis(1)).await;
                    ran.borrow_mut().push(format!("end {id}"));
                    Ok(())
                }
            });
            let command = command.when(move || id != MESSAGES || has_chat);
            entries.push(commands.register(command, "core").unwrap());
        }
        stores.settings.update(|all| {
            all.set_plugin_enabled(ID, true);
            for (key, value) in settings {
                all.set_plugin_setting(ID, key, value.clone());
            }
        });
        let news = Emitter::default();
        let plugins = Plugins::start(slots.clone(), &stores, &news, &commands, &runtime, false);
        Self {
            time: RefCell::new(time),
            stores,
            slots,
            plugins: Some(plugins),
            ran,
            focuses,
            _entries: entries,
        }
    }

    fn wait(&self, millis: u64) {
        self.time
            .borrow_mut()
            .advance(Duration::from_millis(millis));
    }

    fn vim(&self) -> VimMode {
        (*self.slots.vim.all()[0]).clone()
    }

    fn press(&self, keys: &[&str], target: &FocusTarget) -> Vec<bool> {
        let context = KeyContext {
            target: target.clone(),
            is_covered: false,
            is_escape_taken: false,
            is_composing: false,
        };
        let press = |key: &&str| self.slots.keys.handle(&press(key), &context);
        keys.iter().map(press).collect()
    }

    /// The commands that began, once all is done.
    fn started(&self) -> Vec<String> {
        self.wait(100);
        let ran = self.ran.borrow();
        let starts = ran.iter().filter_map(|line| line.strip_prefix("start "));
        starts.map(ToOwned::to_owned).collect()
    }

    fn shown(&self) -> Shown {
        self.vim().shown("direct:ana").unwrap()
    }
}

fn press(key: &str) -> KeyPress {
    let press = |name: &str, shift| KeyPress {
        key: name.to_owned(),
        shift,
        ..KeyPress::default()
    };
    let press = match key {
        "<Esc>" => press("Escape", false),
        "<CR>" => press("Enter", false),
        "<S-CR>" => press("Enter", true),
        _ => press(key, false),
    };
    assert!(key_token(&press).is_some());
    press
}

fn field(text: &str) -> Rc<Field> {
    let end = text.encode_utf16().count();
    let now = TextSelection {
        text: text.to_owned(),
        start: end,
        end,
    };
    Rc::new(Field {
        now: RefCell::new(now),
        ..Field::default()
    })
}

fn composer(field: &Rc<Field>) -> FocusTarget {
    FocusTarget::Composer(Rc::clone(field) as _)
}

fn text(text: &str) -> Json {
    Json::String(text.to_owned())
}

const EMPTY: FocusTarget = FocusTarget::Input {
    escape_clears: false,
};

#[test]
fn a_counted_command_waits_for_the_one_before_it() {
    let here = Here::new(&[]);
    here.press(&["3", "J", "K"], &FocusTarget::MessageList);
    here.wait(100);
    let one = |id| [format!("start {id}"), format!("end {id}")];
    let all = [one(NEXT), one(NEXT), one(NEXT), one(PREVIOUS)].concat();
    assert_eq!(*here.ran.borrow(), all);
}

#[test]
fn from_a_button_only_the_keys_that_write_work() {
    for keys in [&["i"][..], &["a"], &["I"], &["A"], &["g", "i"]] {
        let here = Here::new(&[]);
        assert!(here.press(keys, &FocusTarget::Other).iter().all(|t| *t));
        assert_eq!(here.started(), [COMPOSER], "{keys:?}");
    }
    let here = Here::new(&[]);
    // These two press the button.
    let taken = here.press(&["j", "m", " ", "<CR>"], &FocusTarget::Other);
    assert_eq!(taken, [false; 4]);
    // What was begun is dropped, so the "i" is one of its own.
    assert_eq!(
        here.press(&["g", "<Esc>", "i"], &FocusTarget::Other),
        [true; 3]
    );
    assert_eq!(here.started(), [COMPOSER]);
}

#[test]
fn escape_goes_to_the_messages_from_anywhere() {
    for target in [FocusTarget::Other, EMPTY] {
        let here = Here::new(&[]);
        assert_eq!(here.press(&["<Esc>"], &target), [true]);
        assert_eq!(here.started(), [MESSAGES]);
    }
    let here = Here::new(&[]);
    let full = FocusTarget::Input {
        escape_clears: true,
    };
    assert_eq!(here.press(&["<Esc>", "i"], &full), [false; 2]);
    assert_eq!(here.press(&["i"], &EMPTY), [false]);
    assert!(here.started().is_empty());

    let nowhere = Here::with(&[], false);
    let went = Rc::new(RefCell::new(0));
    let goes = Rc::clone(&went);
    let _listening = nowhere
        .vim()
        .lets_go()
        .subscribe(move |()| *goes.borrow_mut() += 1);
    assert_eq!(nowhere.press(&["<Esc>"], &FocusTarget::Other), [true]);
    assert_eq!(*went.borrow(), 1, "there are no messages to go to");
}

#[test]
fn what_is_open_or_wants_escape_comes_first() {
    let here = Here::new(&[]);
    let context = |is_covered, is_escape_taken| KeyContext {
        target: FocusTarget::Other,
        is_covered,
        is_escape_taken,
        is_composing: false,
    };
    let keys = &here.slots.keys;
    assert!(!keys.handle(&press("i"), &context(true, false)));
    assert!(!keys.handle(&press("<Esc>"), &context(false, true)));
    assert!(here.started().is_empty());
}

#[test]
fn letters_mean_nothing_on_the_messages_but_space_stays() {
    let here = Here::new(&[("leader", text(","))]);
    let taken = here.press(&["x", " "], &FocusTarget::MessageList);
    assert_eq!(taken, [true, false]);
    here.press(&["g"], &FocusTarget::MessageList);
    assert_eq!(here.shown().pending, "g");
    here.wait(1001);
    assert_eq!(here.shown().pending, "", "it waited long enough");
}

#[test]
fn a_composer_has_modes() {
    let here = Here::new(&[]);
    let field = field("hello world");
    let on = composer(&field);
    assert_eq!(here.press(&["x"], &on), [false], "it is typed");
    assert_eq!(here.shown().mode, Mode::Insert);
    assert_eq!(here.press(&["<Esc>"], &on), [true]);
    assert_eq!(here.shown().mode, Mode::Normal);
    assert_eq!(*field.suggests.borrow(), Some(false));
    let now = field.read();
    assert_eq!((now.start, now.end), (10, 11), "a block");
    here.press(&["d"], &on);
    assert_eq!(here.shown().pending, "d");
    here.press(&["b"], &on);
    assert_eq!(field.read().text, "hello d");
    here.press(&["\"", "+", "y", "y"], &on);
    let toasts = here.stores.ui.get().toasts().to_vec();
    let last = toasts.last().unwrap();
    assert_eq!(last.message, "Copied to clipboard");
    here.press(&["<S-CR>"], &on);
    assert!(field.read().text.contains('\n'));
    here.press(&["<CR>"], &on);
    let log = field.log.borrow();
    assert_eq!(*log, ["copy hello d\n", "submit"]);
}

#[test]
fn the_leader_works_in_a_composer_and_leaves_its_text_alone() {
    for leader in [" ", ";", ","] {
        let here = Here::new(&[("leader", text(leader))]);
        let field = field("hello world");
        let taken = here.press(&["<Esc>", leader, "s"], &composer(&field));
        assert_eq!(taken, [true; 3]);
        assert_eq!(here.started(), [SETTINGS]);
        assert_eq!(field.read().text, "hello world");
    }
    let here = Here::new(&[]);
    let dots = field("a.b.c");
    here.press(&["<Esc>", "0", "f", ".", ";"], &composer(&dots));
    assert_eq!(dots.read().start, 3, "it repeats the search");
    let here = Here::new(&[("leader", text(";"))]);
    let semicolon = field("a;b");
    here.press(&["<Esc>", "0", "f", ";"], &composer(&semicolon));
    assert_eq!(semicolon.read().start, 1, "it is what is searched for");
    assert!(here.started().is_empty());
}

#[test]
fn escape_leaves_the_composer_from_normal_mode_whatever_is_in_it() {
    for text in ["", "half typed"] {
        let here = Here::new(&[]);
        let field = field(text);
        here.press(&["<Esc>"], &composer(&field));
        assert!(field.log.borrow().is_empty());
        here.press(&["<Esc>"], &composer(&field));
        assert_eq!(*field.log.borrow(), ["leave"]);
        assert_eq!(field.read().text, text);
    }
}

#[test]
fn without_the_keys_of_the_app_a_letter_begins_to_write() {
    let here = Here::new(&[
        ("navigation", Json::Bool(false)),
        ("startInInsert", Json::Bool(false)),
    ]);
    let ui = &here.stores.ui;
    ui.update(|ui| ui.select_conversation(&ConversationId::direct(&"ana".into()), None));
    let field = field("so ");
    let surface: Rc<dyn TextSurface> = Rc::clone(&field) as _;
    assert_eq!(here.press(&["x"], &FocusTarget::Other), [false]);
    here.vim().focused(&surface);
    assert_eq!(here.shown().mode, Mode::Insert);
    assert_eq!((field.read().start, field.read().end), (3, 3));

    // The composer did not get it: what comes later is not affected.
    here.press(&["<Esc>"], &composer(&field));
    here.press(&["x"], &FocusTarget::Other);
    here.wait(1);
    here.vim().focused(&surface);
    assert_eq!(here.shown().mode, Mode::Normal);
}

#[test]
fn an_input_method_begins_to_write_before_the_block() {
    let here = Here::new(&[]);
    let field = field("abc");
    here.press(&["<Esc>"], &composer(&field));
    here.vim().composing(&(Rc::clone(&field) as _));
    assert_eq!(here.shown().mode, Mode::Insert);
    assert_eq!((field.read().start, field.read().end), (2, 2));
}

#[test]
fn it_greets_once_and_leaves_everything_as_it_was() {
    let mut here = Here::new(&[]);
    here.wait(1);
    let greeting = "Vim mode on — Esc for Normal mode, ? for keys";
    let greets = |here: &Here| {
        let ui = here.stores.ui.get();
        let toasts = ui.toasts().iter();
        toasts.filter(|toast| toast.message == greeting).count()
    };
    assert_eq!(greets(&here), 1);
    let field = field("abc");
    here.press(&["<Esc>"], &composer(&field));
    let switch = |here: &Here, on| {
        let settings = &here.stores.settings;
        settings.update(|settings| settings.set_plugin_enabled(ID, on));
        here.wait(1);
    };
    switch(&here, false);
    let now = field.read();
    assert_eq!(now.start, now.end, "no block");
    assert_eq!(*field.suggests.borrow(), Some(true));
    assert!(here.slots.vim.is_empty() && here.slots.keys.help().is_empty());
    switch(&here, true);
    assert_eq!(greets(&here), 1, "only the first time");
    drop(here.plugins.take());
}

#[test]
fn a_composer_is_as_without_it_until_the_user_wants_it_otherwise() {
    let here = Here::with(&[], true);
    here.wait(1);
    let toasts = here.stores.ui.get().toasts().to_vec();
    assert_eq!(toasts[0].message, "Vim mode on — ? for keys");
    let field = field("so far");
    let on = composer(&field);
    assert_eq!(here.press(&["x", "<Esc>", "d"], &on), [false; 3]);
    assert_eq!(here.vim().shown("direct:ana"), None);
    here.focuses.replace(Some(Rc::clone(&field)));
    // The keys that go to it still say where writing goes on.
    let caret_after = |keys: &[&str]| {
        field.write(&TextSelection {
            text: "so far".to_owned(),
            start: 3,
            end: 3,
        });
        here.press(keys, &FocusTarget::Other);
        let now = field.read();
        (now.start, now.end)
    };
    assert_eq!(caret_after(&["I"]), (0, 0));
    assert_eq!(caret_after(&["A"]), (6, 6));
    assert_eq!(caret_after(&["g", "i"]), (6, 6));
    assert_eq!(caret_after(&["i"]), (3, 3));
    // Nothing is said of modes there are not.
    let help = here.slots.keys.help();
    let titles: Vec<_> = help.iter().map(|group| group.title.as_str()).collect();
    let app = ["Vim · Navigation", "Vim · Focused message", "Vim · App"];
    assert_eq!(titles, app);
    let mut items = help.iter().flat_map(|group| &group.items);
    assert!(items.any(|item| item.title == "Focus the composer"));
}

#[test]
fn the_composer_can_be_left_out() {
    let here = Here::new(&[]);
    let field = field("abc");
    here.press(&["<Esc>"], &composer(&field));
    let settings = &here.stores.settings;
    settings.update(|all| all.set_plugin_setting(ID, "composer", Json::Bool(false)));
    assert_eq!(here.vim().shown("direct:ana"), None);
    assert_eq!(field.read().start, field.read().end);
    assert_eq!(here.press(&["<Esc>"], &composer(&field)), [false]);
}

#[test]
fn the_help_has_the_keys_of_the_leader() {
    let here = Here::new(&[("leader", text(","))]);
    let help = here.slots.keys.help();
    assert_eq!(help.len(), 5);
    let find = |title: &str| {
        let mut items = help.iter().flat_map(|group| &group.items);
        items.find(|item| item.title == title).unwrap().keys.clone()
    };
    assert_eq!(find("Settings"), ", s");
    assert_eq!(find("First loaded message / latest message"), "g g|G");
    assert_eq!(find("Half a page down / up"), "Ctrl+D|Ctrl+U");
}
