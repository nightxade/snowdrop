//! Commands, the shortcuts for them, and what sees keys before them.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use snowdrop_core::commands::key_layer::{
    FocusTarget, KeyContext, KeyHelpGroup, KeyHelpItem, KeyLayer, KeyLayers,
};
use snowdrop_core::commands::record::{
    Recorded, bound_to, conflicts_by_command, keybind_problem, plan_reassign, record,
};
use snowdrop_core::commands::{
    Binding, Command, Commands, DEFAULT_KEYBINDS, DuplicateCommand, Fed, Focus, KeyPress,
    KeySequencer, Keybind, ZOOM_IN_ALIASES, core_ids, default_keybind, format_key_token, key_token,
    keybind_conflicts, parse_key_sequence, resolve_keybinds,
};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind};

type Overrides = IndexMap<String, String>;

/// A press of `key` with the modifiers held: "C" Ctrl, "M" Meta, "A" Alt, "S" Shift.
fn press(held: &str, key: &str) -> KeyPress {
    KeyPress {
        key: key.to_owned(),
        physical: None,
        ctrl: held.contains('C'),
        meta: held.contains('M'),
        alt: held.contains('A'),
        shift: held.contains('S'),
    }
}

/// The same, on the key that types `physical` on a US keyboard.
fn press_at(held: &str, key: &str, physical: char) -> KeyPress {
    KeyPress {
        physical: Some(physical),
        ..press(held, key)
    }
}

fn keys(text: &str) -> Keybind {
    text.parse().unwrap()
}

fn overrides(all: &[(&str, &str)]) -> Overrides {
    let owned = all
        .iter()
        .map(|(id, k)| ((*id).to_owned(), (*k).to_owned()));
    owned.collect()
}

// Shortcuts

#[test]
fn a_shortcut_reads_back_as_it_is_written() {
    for (written, canonical) in [
        ("Mod+Shift+K", "Mod+Shift+K"),
        ("alt+up", "Alt+Up"),
        (" control + Option + esc ", "Ctrl+Alt+Escape"),
        ("Super+Return", "Meta+Enter"),
        ("cmd+spacebar", "Meta+Space"),
        ("Ctrl+Space", "Ctrl+Space"),
        ("Mod+,", "Mod+,"),
        ("Mod+comma", "Mod+,"),
        ("Mod+slash", "Mod+/"),
        ("Mod+period", "Mod+."),
        ("Mod+minus", "Mod+-"),
        ("Mod+plus", "Mod++"),
        ("Ctrl++", "Ctrl++"),
        ("Shift+pgdn", "Shift+PageDown"),
        ("PgUp", "PageUp"),
        ("Left", "Left"),
        ("Right", "Right"),
        ("Down", "Down"),
        ("Del", "Delete"),
        ("f12", "F12"),
        ("ß", "SS"),
    ] {
        assert_eq!(keys(written).to_string(), canonical, "{written}");
        if canonical != "SS" {
            assert_eq!(keys(canonical), keys(written));
        }
    }
    for wrong in ["", "  ", "Hyper+K", "Mod+", "+", "++", "Mod+K+J"] {
        assert!(wrong.parse::<Keybind>().is_err(), "{wrong}");
    }
}

#[test]
fn a_shortcut_wants_exactly_its_modifiers() {
    assert!(keys("Mod+K").matches(&press("C", "k")));
    assert!(keys("Ctrl+K").matches(&press("C", "k")));
    assert!(keys("Mod+Shift+K").matches(&press("CS", "K")));
    assert!(keys("Meta+K").matches(&press("M", "k")));
    for held in ["", "M", "CS", "CA", "CM", "S"] {
        assert!(!keys("Mod+K").matches(&press(held, "k")), "{held}");
    }
}

#[test]
fn the_place_of_a_key_counts_only_where_the_layout_types_no_ascii() {
    assert!(keys("Mod+K").matches(&press_at("C", "л", 'k')));
    assert!(keys("Mod+Shift+?").matches(&press_at("CS", "?", '/')));
    // Dvorak: the key at "/" types "z", the one at "k" types "t", the one at "v" types "k".
    assert!(!keys("Mod+/").matches(&press_at("C", "z", '/')));
    assert!(!keys("Mod+K").matches(&press_at("C", "t", 'k')));
    assert!(keys("Mod+K").matches(&press_at("C", "k", 'v')));
}

#[test]
fn a_press_matches_what_it_recorded() {
    for (press, recorded) in [
        (press_at("CS", "?", '/'), "Mod+Shift+?"),
        (press_at("C", "z", '/'), "Mod+Z"),
        (press_at("A", "л", 'k'), "Alt+K"),
        (press("MS", "K"), "Meta+Shift+K"),
        (press("AS", "ArrowUp"), "Alt+Shift+Up"),
        (press("C", "é"), "Mod+É"),
        (press("", " "), "Space"),
    ] {
        let keybind = Keybind::from_press(&press).unwrap();
        assert_eq!(keybind.to_string(), recorded);
        assert!(keybind.matches(&press) && keys(recorded).matches(&press));
    }
    for modifier in ["Shift", "Control", "Alt", "Meta", "OS", "AltGraph"] {
        assert_eq!(Keybind::from_press(&press("S", modifier)), None);
    }
}

#[test]
fn a_shortcut_is_shown_in_words() {
    for (written, label) in [
        ("Mod+Shift+K", "Ctrl+Shift+K"),
        ("Ctrl+K", "Ctrl+K"),
        ("Meta+Alt+Enter", "Win+Alt+Enter"),
        ("Alt+Up", "Alt+↑"),
        ("Down", "↓"),
        ("Left", "←"),
        ("Right", "→"),
        ("Escape", "Esc"),
        ("Space", "Space"),
        ("PageUp", "PgUp"),
        ("Shift+PageDown", "Shift+PgDn"),
        ("Delete", "Del"),
        ("backspace", "Backspace"),
    ] {
        assert_eq!(keys(written).label(), label);
    }
}

// Commands

struct Fixture {
    time: TestRuntime,
    commands: Commands,
    ran: Rc<RefCell<Vec<&'static str>>>,
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(0);
        let commands = Commands::new(time.runtime.clone());
        Self {
            time,
            commands,
            ran: Rc::default(),
        }
    }

    /// Adds a command that notes that it ran.
    fn add(&self, id: &'static str, keybind: Option<&'static str>, change: fn(&mut Command)) {
        let ran = Rc::clone(&self.ran);
        let mut command = Command::new(id, id, move || ran.borrow_mut().push(id));
        command.keybind = keybind;
        change(&mut command);
        self.commands.register(command, "core").unwrap().keep();
    }

    fn with(all: &[(&'static str, Option<&'static str>)]) -> Self {
        let f = Self::new();
        for (id, keybind) in all {
            f.add(id, *keybind, |_| ());
        }
        f
    }

    fn found(&self, press: &KeyPress, focus: Focus, own: &Overrides) -> Option<String> {
        let command = self.commands.for_press(press, focus, own);
        command.map(|c| c.id.clone())
    }

    fn hit(&self, press: &KeyPress) -> Option<String> {
        self.found(press, Focus::default(), &Overrides::new())
    }
}

#[test]
fn a_command_is_there_until_whoever_added_it_lets_go() {
    let f = Fixture::new();
    let changes = Rc::new(Cell::new(0));
    let counted = Rc::clone(&changes);
    let _heard = f.commands.subscribe(move || counted.set(counted.get() + 1));
    let entry = f.commands.register(Command::new("a", "A", || ()), "vim");
    assert_eq!(f.commands.get("a").unwrap().owner, "vim");
    let again = f.commands.register(Command::new("a", "B", || ()), "core");
    assert_eq!(again.unwrap_err(), DuplicateCommand("a".into()));
    drop(entry);
    assert!(f.commands.all().is_empty());
    assert_eq!(changes.get(), 2);
}

#[test]
fn running_a_command_says_how_it_went() {
    let mut f = Fixture::with(&[("fine", None)]);
    let failing = Command::slow("fails", "", || async {
        Err(Error::new(ErrorKind::Internal, "x"))
    });
    f.commands.register(failing, "core").unwrap().keep();
    let ran = Rc::clone(&f.ran);
    let off = Command::new("off", "", move || ran.borrow_mut().push("off")).when(|| false);
    f.commands.register(off, "core").unwrap().keep();
    for (id, went) in [
        ("fine", true),
        ("fails", false),
        ("off", false),
        ("none", false),
    ] {
        let work = f.commands.execute(id);
        assert_eq!(f.time.block_on(work), went, "{id}");
    }
    assert_eq!(f.ran.take(), ["fine"]);
}

#[test]
fn a_command_runs_at_once_and_to_its_end_whoever_waits() {
    let mut f = Fixture::with(&[("quick", None)]);
    drop(f.commands.execute("quick"));
    assert_eq!(f.ran.take(), ["quick"]);
    let (runtime, ran) = (f.time.runtime.clone(), Rc::clone(&f.ran));
    let slow = Command::slow("slow", "", move || {
        let (runtime, ran) = (runtime.clone(), Rc::clone(&ran));
        async move {
            runtime.sleep(Duration::from_secs(1)).await;
            ran.borrow_mut().push("slow");
            Ok(())
        }
    });
    f.commands.register(slow, "core").unwrap().keep();
    drop(f.commands.execute("slow"));
    f.time.advance(Duration::from_secs(1));
    assert_eq!(f.ran.take(), ["slow"]);
}

#[test]
fn a_press_finds_the_command_that_can_be_run_where_the_focus_is() {
    let f = Fixture::with(&[("toggle", Some("Mod+Shift+M")), ("shadowed", None)]);
    f.add("switcher", Some("Mod+K"), |c| c.allow_in_inputs = true);
    f.add("zoom", Some("Mod+="), |c| c.global = true);
    let off = Command::new("off", "", || ()).when(|| false);
    let off = Command {
        keybind: Some("Mod+J"),
        ..off
    };
    f.commands.register(off, "core").unwrap().keep();
    f.add("on", Some("Mod+J"), |_| ());
    let (toggle, switcher, zoom) = (press("CS", "M"), press("C", "k"), press("C", "="));
    let none = Overrides::new();
    let typing = Focus {
        is_typing: true,
        ..Focus::default()
    };
    let dialog = Focus {
        is_dialog_open: true,
        ..Focus::default()
    };
    for (press, plain, typed, covered) in [
        (&toggle, Some("toggle"), None, None),
        (&switcher, Some("switcher"), Some("switcher"), None),
        (&zoom, Some("zoom"), None, Some("zoom")),
        (&press_at("C", "j", 'j'), Some("on"), None, None),
        (&press("", "x"), None, None, None),
    ] {
        assert_eq!(f.hit(press).as_deref(), plain);
        assert_eq!(f.found(press, typing, &none).as_deref(), typed);
        assert_eq!(f.found(press, dialog, &none).as_deref(), covered);
    }
    let own = overrides(&[("toggle", "Alt+M")]);
    let at = |press: &KeyPress| f.found(press, Focus::default(), &own);
    assert_eq!(at(&toggle), None);
    assert_eq!(at(&press("A", "m")).as_deref(), Some("toggle"));
    assert!(f.ran.borrow().is_empty(), "the window runs it");
}

#[test]
fn a_command_has_its_other_keys_until_its_shortcut_is_changed() {
    let f = Fixture::new();
    f.add("in", Some("Mod+="), |c| c.aliases = &ZOOM_IN_ALIASES);
    let presses = [press("C", "="), press("C", "+"), press("CS", "+")];
    assert!(presses.iter().all(|p| f.hit(p).is_some()));
    for own in ["Alt+Z", ""] {
        let own = overrides(&[("in", own)]);
        let hits = |p| f.found(p, Focus::default(), &own).is_some();
        assert!(!presses.iter().any(hits));
        assert_eq!(hits(&press("A", "z")), !own["in"].is_empty());
    }
}

#[test]
fn the_users_keys_win_and_clashes_are_found() {
    let f = Fixture::with(&[
        ("a", Some("Mod+K")),
        ("b", Some("Mod+J")),
        ("c", Some("Mod+L")),
        ("d", None),
        ("e", Some("Mod+E")),
    ]);
    let own = overrides(&[("b", "Mod+K"), ("c", ""), ("d", "Mod+K"), ("e", "Oops+E")]);
    let all = f.commands.all();
    let bound = resolve_keybinds(&all, &own);
    assert_eq!(bound.keys().collect::<Vec<_>>(), ["a", "b", "d"]);
    assert_eq!(keybind_conflicts(&bound), [["a", "b", "d"]]);
    let clash = conflicts_by_command(&all, &own);
    assert_eq!(
        (&clash["a"], &clash["d"]),
        (&vec!["b".into(), "d".into()], &vec!["a".into(), "b".into()])
    );
    assert!(conflicts_by_command(&all, &Overrides::new()).is_empty());
}

#[test]
fn the_default_keys_are_those_in_the_handbook_and_none_clash() {
    let f = Fixture::new();
    for (id, keybind) in DEFAULT_KEYBINDS {
        f.add(id, Some(keybind), |_| ());
        assert_eq!(default_keybind(id), Some(keybind));
    }
    let handbook = include_str!("../../../../docs/KEYBOARD.md");
    for (id, keybind) in DEFAULT_KEYBINDS {
        let shown = keys(keybind).label().replace("Ctrl", "Mod");
        let shown = shown.replace("PgDn", "PageDown");
        assert!(handbook.contains(&shown), "{id} {shown}");
    }
    let mut bound = resolve_keybinds(&f.commands.all(), &Overrides::new());
    for alias in ZOOM_IN_ALIASES {
        bound.insert(alias.to_owned(), keys(alias));
    }
    assert!(keybind_conflicts(&bound).is_empty());
    assert_eq!(bound.len(), 23);
    assert_eq!(default_keybind("core.nextSpace"), None);
    let mark_read = f.hit(&press("", "Escape"));
    assert_eq!(mark_read.as_deref(), Some(core_ids::MARK_READ));
}

// Changing shortcuts

#[test]
fn recording_takes_the_next_real_press() {
    let set = |keys: &str| Some(Recorded::Set(keys.to_owned()));
    for (press, recorded) in [
        (press("C", "Control"), None),
        (press_at("C", "k", 'k'), set("Mod+K")),
        (press("AS", "ArrowUp"), set("Alt+Shift+Up")),
        (press("", "Escape"), Some(Recorded::Cancel)),
        (press("S", "Escape"), set("Shift+Escape")),
        (press("", "Tab"), Some(Recorded::Cancel)),
        (press("S", "Tab"), Some(Recorded::Cancel)),
        (press("C", "Tab"), set("Mod+Tab")),
        (press("", "Backspace"), Some(Recorded::Unbind)),
        (press("", "Delete"), Some(Recorded::Unbind)),
        (press("C", "Delete"), set("Mod+Delete")),
    ] {
        assert_eq!(record(&press), recorded, "{press:?}");
    }
}

#[test]
fn keys_needed_for_typing_and_moving_around_are_refused() {
    let command = |keybind, allow_in_inputs| Command {
        keybind,
        allow_in_inputs,
        ..Command::new("x", "X", || ())
    };
    let any = command(None, false);
    let problem = |keys| keybind_problem(keys, &any).unwrap_or_default();
    for keys in ["K", "Shift+K", "/", "1", "Enter", "Shift+Enter", "Space"] {
        assert!(problem(keys).contains("Enter, Space and plain"), "{keys}");
    }
    for keys in "Up Down Left Right Home End PageUp PageDown Escape".split(' ') {
        assert!(problem(keys).contains("arrows, Home, End"), "{keys}");
    }
    for keys in "Mod+K Shift+PageDown Alt+Enter Mod+Space Alt+Up Shift+Escape F2".split(' ') {
        assert_eq!(problem(keys), "", "{keys}");
    }
    assert!(problem("Hyper+K").contains("can’t be used"));

    let typing = command(Some("k"), true);
    let problem = keybind_problem("K", &typing).unwrap();
    assert!(problem.contains("while typing"));
    for keys in ["Mod+K", "F2"] {
        assert_eq!(keybind_problem(keys, &typing), None);
    }
    // Its own default is always fine otherwise.
    for keys in ["Enter", "J", "Up"] {
        assert_eq!(keybind_problem(keys, &command(Some(keys), false)), None);
        assert!(keybind_problem(keys, &command(Some("F2"), false)).is_some());
    }
}

#[test]
fn taking_keys_from_another_command_leaves_it_without() {
    let f = Fixture::with(&[("a", Some("Mod+K")), ("b", Some("Mod+J"))]);
    let all = f.commands.all();
    let none = Overrides::new();
    assert_eq!(bound_to(&all, &none, "mod+k", "b"), ["a"]);
    assert!(bound_to(&all, &none, "Mod+K", "a").is_empty());
    assert!(bound_to(&all, &overrides(&[("a", "")]), "Mod+K", "b").is_empty());
    assert!(bound_to(&all, &none, "Oops+K", "b").is_empty());
    let plan = plan_reassign(&all[1], "Mod+K", &["a".into()]);
    assert_eq!(
        plan,
        [
            ("b".into(), Some("Mod+K".into())),
            ("a".into(), Some(String::new()))
        ]
    );
    assert_eq!(plan_reassign(&all[1], "Mod+J", &[]), [("b".into(), None)]);
}

// Keys as Vim writes them

#[test]
fn a_press_is_written_as_vim_does() {
    for (press, token) in [
        (press_at("", "j", 'j'), "j"),
        (press_at("S", "G", 'g'), "G"),
        (press_at("S", "$", '4'), "$"),
        (press_at("", " ", ' '), " "),
        (press("", "Escape"), "<Esc>"),
        (press("S", "Escape"), "<Esc>"),
        (press("", "Enter"), "<CR>"),
        (press("", "Backspace"), "<BS>"),
        (press("", "Delete"), "<Del>"),
        (press("", "ArrowDown"), "<Down>"),
        (press_at("C", "d", 'd'), "<C-d>"),
        (press_at("CS", "D", 'd'), "<C-S-d>"),
        (press_at("C", "[", '['), "<C-[>"),
        (press_at("CS", "{", '['), "<C-{>"),
        (press("C", "Enter"), "<C-CR>"),
        (press("CS", "Enter"), "<C-S-CR>"),
        (press("M", "k"), "<D-k>"),
        (press("CAM", "j"), "<C-A-D-j>"),
        // Dvorak has its own letters; Russian ones go by their place.
        (press_at("", "h", 'j'), "h"),
        (press_at("", "о", 'j'), "j"),
        (press_at("S", "П", 'g'), "G"),
        (press_at("C", "в", 'd'), "<C-d>"),
        (press_at("S", "Ж", ';'), ":"),
        (press_at("", "Dead", '['), "["),
        (press("", "é"), "é"),
        (press_at("S", "№", '3'), "№"),
    ] {
        assert_eq!(key_token(&press).as_deref(), Some(token), "{press:?}");
    }
    for key in ["Shift", "Control", "Meta", "CapsLock", "Fn", "F5", "Dead"] {
        assert_eq!(key_token(&press("", key)), None, "{key}");
    }
}

#[test]
fn keys_are_shown_in_words_and_split() {
    for (token, shown) in [
        ("<C-d>", "Ctrl+D"),
        ("<A-S-Up>", "Alt+Shift+Up"),
        ("<D-k>", "Cmd+K"),
        ("<Esc>", "Esc"),
        ("<CR>", "Enter"),
        ("<BS>", "Backspace"),
        (" ", "Space"),
        ("g", "g"),
        ("<", "<"),
        ("<>", "<>"),
    ] {
        assert_eq!(format_key_token(token), shown);
    }
    for (keys, leader, split) in [
        ("gg", " ", &["g", "g"][..]),
        ("<C-d>x", " ", &["<C-d>", "x"]),
        ("<leader>s", " ", &[" ", "s"]),
        ("<Leader>s", ",", &[",", "s"]),
        ("<Space>f", ",", &[" ", "f"]),
        ("a<b", " ", &["a", "<", "b"]),
        ("<>", " ", &["<", ">"]),
        ("👍x", " ", &["👍", "x"]),
    ] {
        assert_eq!(parse_key_sequence(keys, leader), split);
    }
}

struct Typing {
    time: TestRuntime,
    keys: KeySequencer<&'static str>,
    pending: Rc<RefCell<Vec<String>>>,
}

fn typing(wait: u64) -> Typing {
    let time = TestRuntime::starting_at(0);
    let pending: Rc<RefCell<Vec<String>>> = Rc::default();
    let heard = Rc::clone(&pending);
    let bindings = ["j", "gg", "gt", "G", "0"].map(|keys| Binding {
        keys: parse_key_sequence(keys, " "),
        countable: keys != "G",
        action: keys,
    });
    let keys = KeySequencer::new(
        time.runtime.clone(),
        bindings.into(),
        move || Duration::from_millis(wait),
        move |typed| heard.borrow_mut().push(typed.to_owned()),
    );
    Typing {
        time,
        keys,
        pending,
    }
}

impl Typing {
    /// What the last of these keys came to.
    fn feed(&self, tokens: &str) -> Fed<&'static str> {
        let fed = tokens.chars().map(|key| self.keys.feed(&key.to_string()));
        fed.last().unwrap()
    }
}

#[test]
fn keys_after_each_other_and_counts_make_a_binding() {
    let t = typing(1000);
    for (tokens, fed) in [
        ("j", Fed::Matched("j", None)),
        ("g", Fed::Pending),
        ("g", Fed::Matched("gg", None)),
        ("gt", Fed::Matched("gt", None)),
        // A first zero is a key, a later one is part of the count.
        ("10j", Fed::Matched("j", Some(10))),
        ("3gg", Fed::Matched("gg", Some(3))),
        ("0", Fed::Matched("0", None)),
        ("5G", Fed::Matched("G", None)),
        ("99999j", Fed::Matched("j", Some(9999))),
        ("99999999999999999999j", Fed::Matched("j", Some(9999))),
        // A key that leads nowhere is taken after others, and is anybody's by itself.
        ("gx", Fed::Dropped),
        ("3x", Fed::Dropped),
        ("x", Fed::Unknown),
        // After a key a digit is a key.
        ("g3", Fed::Dropped),
    ] {
        assert_eq!(t.feed(tokens), fed, "{tokens}");
    }
    assert!(Fed::<()>::Dropped.is_taken() && !Fed::<()>::Unknown.is_taken());
    t.pending.take();
    t.feed("3gg");
    assert_eq!(t.pending.take(), ["3", "3g", ""]);
    t.feed("jx");
    assert!(t.pending.take().is_empty());
}

#[test]
fn an_unfinished_binding_is_dropped_after_a_while() {
    let mut t = typing(500);
    t.feed("4");
    t.time.advance(Duration::from_millis(400));
    t.feed("g");
    t.time.advance(Duration::from_millis(499));
    assert_eq!(t.keys.pending(), "4g");
    t.time.advance(Duration::from_millis(1));
    assert!(!t.keys.is_pending());
    assert_eq!(t.pending.take().last().unwrap(), "");
    assert_eq!(t.feed("t"), Fed::Unknown);
    t.feed("4g");
    t.keys.reset();
    assert_eq!(t.keys.pending(), "");
    // Zero is no limit.
    let mut t = typing(0);
    t.feed("g");
    t.time.advance(Duration::from_secs(3600));
    assert!(t.keys.is_pending());
}

// Layers

struct Layer {
    name: &'static str,
    takes: &'static str,
    seen: Rc<RefCell<Vec<String>>>,
}

impl KeyLayer for Layer {
    fn on_key(&self, token: &str, _press: &KeyPress, context: &KeyContext) -> bool {
        let target = &context.target;
        let line = format!("{} {token} {target:?}", self.name);
        self.seen.borrow_mut().push(line);
        self.takes.contains(token)
    }

    fn help(&self) -> Vec<KeyHelpGroup> {
        let item = KeyHelpItem {
            keys: "j|↓".into(),
            title: "Next".into(),
        };
        vec![KeyHelpGroup {
            title: self.name.into(),
            items: vec![item],
        }]
    }
}

#[test]
fn layers_get_keys_newest_first_until_one_takes_it() {
    let layers = KeyLayers::default();
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let layer = |name, takes| Layer {
        name,
        takes,
        seen: Rc::clone(&seen),
    };
    let context = KeyContext {
        target: FocusTarget::Message,
        is_covered: false,
        is_escape_taken: false,
        is_composing: false,
    };
    assert!(!layers.handle(&press("", "x"), &context));
    let changes = Rc::new(Cell::new(0));
    let counted = Rc::clone(&changes);
    let _heard = layers.subscribe(move || counted.set(counted.get() + 1));
    let _bottom = layers.add(layer("bottom", "xy"));
    let top = layers.add(layer("top", "x"));
    let titles: Vec<_> = layers.help().into_iter().map(|g| g.title).collect();
    assert_eq!(titles, ["bottom", "top"]);
    assert!(layers.handle(&press("", "x"), &context));
    assert!(layers.handle(&press("", "y"), &context));
    assert!(!layers.handle(&press("", "z"), &context));
    assert_eq!(
        seen.take(),
        [
            "top x Message",
            "top y Message",
            "bottom y Message",
            "top z Message",
            "bottom z Message"
        ]
    );
    // An input method's keys and modifiers by themselves are nobody's.
    let composing = KeyContext {
        is_composing: true,
        ..context.clone()
    };
    assert!(!layers.handle(&press("", "x"), &composing));
    assert!(!layers.handle(&press("S", "Shift"), &context));
    assert!(seen.take().is_empty());
    drop(top);
    layers.handle(&press("", "x"), &context);
    assert_eq!(seen.take(), ["bottom x Message"]);
    assert_eq!(changes.get(), 3);
}
