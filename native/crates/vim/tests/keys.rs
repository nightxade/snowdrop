//! What Vim's keys do to a text. "|" is the cursor.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use serde::Deserialize;
use snowdrop_core::commands::parse_key_sequence;
use snowdrop_vim::{Effect, Mode, Place, Vim};

const FAMILY: &str = "👨‍👩‍👧";

fn start_in(marked: &str, mode: Mode) -> Vim {
    let cursor = marked.find('|').unwrap_or(0);
    let units = marked[..cursor].encode_utf16().count();
    Vim::new(&marked.replacen('|', "", 1), units, mode)
}

fn start(marked: &str) -> Vim {
    start_in(marked, Mode::Normal)
}

/// What a field does with a key that is left to it.
fn type_into(vim: &mut Vim, key: &str) {
    let mut units: Vec<u16> = vim.text().encode_utf16().collect();
    let mut cursor = vim.cursor();
    match key {
        "<BS>" => {
            let from = cursor.saturating_sub(1);
            units.drain(from..cursor);
            cursor = from;
        }
        "<Left>" => cursor = cursor.saturating_sub(1),
        "<CR>" => {
            units.insert(cursor, u16::from(b'\n'));
            cursor += 1;
        }
        key => {
            let typed: Vec<u16> = key.encode_utf16().collect();
            units.splice(cursor..cursor, typed.iter().copied());
            cursor += typed.len();
        }
    }
    vim.sync(&String::from_utf16(&units).unwrap(), cursor, cursor);
}

fn press(vim: &mut Vim, keys: &str) -> Vec<Effect> {
    let mut effects = Vec::new();
    for key in parse_key_sequence(keys, " ") {
        let fed = vim.feed(&key);
        if !fed.is_taken && vim.mode() == Mode::Insert {
            type_into(vim, &key);
        }
        effects.extend(fed.effects);
    }
    effects
}

fn show(vim: &Vim) -> String {
    let units: Vec<u16> = vim.text().encode_utf16().collect();
    let (before, after) = units.split_at(vim.cursor());
    let [before, after] = [before, after].map(|part| String::from_utf16(part).unwrap());
    format!("{before}|{after}")
}

fn after(marked: &str, keys: &str) -> Vim {
    let mut vim = start(marked);
    press(&mut vim, keys);
    vim
}

fn all(cases: &[(&str, &str, &str)]) {
    for (before, keys, expected) in cases {
        assert_eq!(show(&after(before, keys)), *expected, "{before:?} {keys}");
    }
}

fn selected(vim: &Vim) -> String {
    let units: Vec<u16> = vim.text().encode_utf16().collect();
    let (start, end) = vim.selection();
    String::from_utf16(&units[start..end]).unwrap()
}

#[test]
fn motions() {
    all(&[
        ("hello w|orld", "h", "hello |world"),
        ("hello w|orld", "3h", "hell|o world"),
        ("|hello", "h", "|hello"),
        ("hel|lo", "l", "hell|o"),
        ("hel|lo", "9l", "hell|o"),
        ("he|llo", "$", "hell|o"),
        ("  he|llo", "0", "|  hello"),
        ("  he|llo", "^", "  |hello"),
        ("|one two-three  four", "w", "one |two-three  four"),
        ("|one two-three  four", "3w", "one two-|three  four"),
        ("|one two-three  four", "2W", "one two-three  |four"),
        ("one two-three  fo|ur", "b", "one two-three  |four"),
        ("one two-three  fo|ur", "2b", "one two-|three  four"),
        ("one two-three  fo|ur", "B", "one two-three  |four"),
        ("one two-three  |four", "B", "one |two-three  four"),
        ("|one two-three", "e", "on|e two-three"),
        ("|one two-three", "2e", "one tw|o-three"),
        ("|one two-three", "2E", "one two-thre|e"),
        ("|a\n\nb", "w", "a\n|\nb"),
        ("a\n|\nb", "w", "a\n\n|b"),
        ("a\n\n|b", "b", "a\n|\nb"),
        ("ab|c\nd\nefgh", "j", "abc\n|d\nefgh"),
        ("ab|c\nd\nefgh", "2j", "abc\nd\nef|gh"),
        ("abc\nd\nef|gh", "k", "abc\n|d\nefgh"),
        ("abc\nd\nef|gh", "2k", "ab|c\nd\nefgh"),
        ("|abc\nd", "k", "|abc\nd"),
        ("abc\n|d", "j", "abc\n|d"),
        ("a|bc\nlonger line", "$j", "abc\nlonger lin|e"),
        ("a\n  b\n|c", "gg", "|a\n  b\nc"),
        ("|a\n  b\nc", "G", "a\n  b\n|c"),
        ("|a\n  b\nc", "2G", "a\n  |b\nc"),
        ("a\n  b\n|c", "2gg", "a\n  |b\nc"),
        ("|say (hi [there])", "%", "say (hi [there]|)"),
        ("say (hi [there]|)", "%", "say |(hi [there])"),
        ("say (hi |[there])", "%", "say (hi [there|])"),
        ("|a,b,c,d", "f,", "a|,b,c,d"),
        ("|a,b,c,d", "2f,", "a,b|,c,d"),
        ("|a,b,c,d", "f,;;", "a,b,c|,d"),
        ("|a,b,c,d", "f,;,", "a|,b,c,d"),
        ("|a,b,c,d", "t,", "|a,b,c,d"),
        ("a|,b,c,d", "t,", "a,|b,c,d"),
        ("|a,b,c,d", "t,;", "a,|b,c,d"),
        ("a,b,c,|d", "F,", "a,b,c|,d"),
        ("a,b,c,|d", "2F,", "a,b|,c,d"),
        ("a,b,c,|d", "T,", "a,b,c,|d"),
        ("a,b,c|,d", "T,", "a,b,|c,d"),
        ("|abc", "fz", "|abc"),
        ("a|👨‍👩‍👧b", "l", "a👨‍👩‍👧|b"),
        ("a👨‍👩‍👧|b", "h", "a|👨‍👩‍👧b"),
        ("|🇫🇷🇩🇪x", "2l", "🇫🇷🇩🇪|x"),
        ("abc|def\nx\nabcdefgh", "jj", "abcdef\nx\nabc|defgh"),
    ]);
}

#[test]
fn operators_and_objects() {
    all(&[
        ("one |two three", "dw", "one |three"),
        ("one |two three", "d2w", "one| "),
        ("one |two three", "2dw", "one| "),
        ("one |two\nthree", "dw", "one| \nthree"),
        ("one |two three", "de", "one | three"),
        ("one |two three", "db", "|two three"),
        ("one t|wo three", "d$", "one |t"),
        ("one t|wo three", "D", "one |t"),
        ("one t|wo three", "d0", "|wo three"),
        ("one t|wo three", "dfe", "one t|e"),
        ("one t|wo three", "dte", "one t|ee"),
        ("a\n|b\nc", "dd", "a\n|c"),
        ("a\nb\n|c", "dd", "a\n|b"),
        ("|only", "dd", "|"),
        ("|a\nb\nc", "2dd", "|c"),
        ("|a\nb\nc", "dj", "|c"),
        ("a\nb\n|c", "dk", "|a"),
        ("a\n|b\nc", "dG", "|a"),
        ("a\n|b\nc", "dgg", "|c"),
        ("x (a|b c) y", "di(", "x (|) y"),
        ("x (a|b c) y", "da(", "x | y"),
        ("x (a (b|) c) y", "d2i(", "x (|) y"),
        ("x [a|b] y", "di[", "x [|] y"),
        ("x {a|b} y", "diB", "x {|} y"),
        ("x <a|b> y", "di<", "x <|> y"),
        ("x (a|b) y", "dib", "x (|) y"),
        ("f(|) y", "di(", "f(|) y"),
        ("say \"he|llo\" now", "di\"", "say \"|\" now"),
        ("say \"he|llo\" now", "da\"", "say |now"),
        ("say |\"hello\" now", "di\"", "say \"|\" now"),
        ("|say \"hello\" now", "di\"", "say \"|\" now"),
        ("it's 'q|uote' ok", "di'", "it's '|' ok"),
        ("one t|wo three", "diw", "one | three"),
        ("one t|wo three", "daw", "one |three"),
        ("one two t|hree", "daw", "one tw|o"),
        ("a-b c|-d e", "diW", "a-b | e"),
        ("a-b c|-d e", "daW", "a-b |e"),
        ("one |  two", "diw", "one|two"),
        ("one |two three", "cwnew<Esc>", "one ne|w three"),
        ("one |two three", "c2wx<Esc>", "one |x"),
        ("one t|wo three", "ciwX<Esc>", "one |X three"),
        ("say \"he|llo\"", "ci\"bye<Esc>", "say \"by|e\""),
        ("a\n  |bc\nd", "ccnew<Esc>", "a\nne|w\nd"),
        ("one t|wo", "Cx<Esc>", "one t|x"),
        ("a|bc", "sX<Esc>", "a|Xc"),
        ("a|bc", "2sX<Esc>", "a|X"),
        ("a|bc\nd", "Snew<Esc>", "ne|w\nd"),
        ("|one two", "yiwP", "on|eone two"),
        ("|one two", "yiw$p", "one twoon|e"),
        ("|one two", "yw$p", "one twoone| "),
        ("|a\nb", "yyp", "a\n|a\nb"),
        ("|a\nb", "yyjp", "a\nb\n|a"),
        ("a\n|b", "yyP", "a\n|b\nb"),
        ("a\n|b", "Yp", "a\nb\n|b"),
        ("|a", "yy3p", "a\n|a\na\na"),
        ("|ab", "xp", "b|a"),
        ("|a\nb", "ddp", "b\n|a"),
        ("|one", "y$", "|one"),
        ("|a\nb", ">>", "  |a\nb"),
        ("|a\nb", "2>>", "  |a\n  b"),
        ("|a\nb", ">j", "  |a\n  b"),
        ("    |a", "<<", "  |a"),
    ]);
}

#[test]
fn commands() {
    all(&[
        ("a|bcd", "x", "a|cd"),
        ("a|bcd", "2x", "a|d"),
        ("a|bcd", "9x", "|a"),
        ("abc|d", "x", "ab|c"),
        ("ab|cd", "X", "a|cd"),
        ("ab|cd", "5X", "|cd"),
        ("a|bcd", "rZ", "a|Zcd"),
        ("a|bcd", "3rZ", "aZZ|Z"),
        ("a|bcd", "4rZ", "a|bcd"),
        ("a|b cd", "r<CR>", "a\n| cd"),
        ("|abC", "~", "A|bC"),
        ("|abC", "3~", "AB|c"),
        ("a|\n  b\nc", "J", "a| b\nc"),
        ("|a\nb\nc", "3J", "a b| c"),
        ("|a\n", "J", "|a"),
        ("|f(\n)", "J", "f(|)"),
        ("a|👨‍👩‍👧b", "x", "a|b"),
        ("a|👨‍👩‍👧b", "r!", "a|!b"),
        ("|🇫🇷", "x", "|"),
        ("|a\nb", "onew<Esc>", "a\nne|w\nb"),
        ("a\n|b", "Onew<Esc>", "a\nne|w\nb"),
        ("|a", "ox<Esc>", "a\n|x"),
        ("a|bc", "iX<Esc>", "a|Xbc"),
        ("a|bc", "aX<Esc>", "ab|Xc"),
        ("  a|bc", "IX<Esc>", "  |Xabc"),
        ("a|bc\nd", "AX<Esc>", "abc|X\nd"),
        ("a|b", "3ixy<Esc>", "axyxyx|yb"),
    ]);
}

#[test]
fn an_empty_text() {
    all(&[("|", "ihi<Esc>", "h|i"), ("|", "ahi<Esc>", "h|i")]);
}

#[test]
fn counts() {
    all(&[
        ("|a b c d e f g", "2d3w", "|g"),
        ("abc|def", "0", "|abcdef"),
        ("|abcdefghijklm", "10l", "abcdefghij|klm"),
    ]);
}

#[test]
fn repeating() {
    all(&[
        ("|abcdef", "x..", "|def"),
        ("|abcdef", "2x.", "|ef"),
        ("|abcdef", "x3.", "|ef"),
        ("|a\nb\nc\nd", "dd.", "|c\nd"),
        ("|one two three four", "cwX<Esc>w.", "X |X three four"),
        ("|a b", "iZ<Esc>w.", "Za |Zb"),
        ("|ab", "AZ<Esc>j.", "abZ|Z"),
        ("|abc", "~.", "AB|c"),
        ("|a b c", "dw.", "|c"),
        ("a\n|b", "onew<Esc>.", "a\nb\nnew\nne|w"),
        ("a|bc", ".", "a|bc"),
    ]);
}

#[test]
fn visual_mode() {
    all(&[
        ("one |two three", "ved", "one | three"),
        ("one |two three", "vex", "one | three"),
        ("one |two three", "vecX<Esc>", "one |X three"),
        ("one |two three", "veyP", "one tw|otwo three"),
        ("one |two three", "ve~", "one |TWO three"),
        ("one |two three", "veU", "one |TWO three"),
        ("one |TWO three", "veu", "one |two three"),
        ("one |two three", "verx", "one |xxx three"),
        ("a\n|b\nc", "Vd", "a\n|c"),
        ("a\n|b\nc", "Vjd", "|a"),
        ("a\n|b\nc", "Vy", "a\n|b\nc"),
        ("a\n|b\nc", "Vj>", "a\n  |b\n  c"),
        ("|a\nb\nc", "VjJ", "a| b\nc"),
        ("|ab cd", "vd", "|b cd"),
        ("one |two", "v<Esc>", "one |two"),
        ("one |two", "vv", "one |two"),
    ]);
}

#[test]
fn every_key_is_safe_in_an_empty_text() {
    let keys = [
        "h", "l", "j", "k", "w", "b", "e", "$", "0", "x", "X", "dd", "dw", "D", "J", "~", "p", "u",
        ".", "%", "gg", "G", "yy", "diw", "ci\"",
    ];
    for keys in keys {
        let vim = after("|", keys);
        assert_eq!((vim.text(), vim.cursor()), ("", 0), "{keys}");
    }
}

#[test]
fn an_emoji_of_several_parts_is_one_character() {
    let family = |marked: &str| marked.replace('F', FAMILY);
    for (before, keys, expected) in [
        ("a|Fb", "l", "aF|b"),
        ("aF|b", "h", "a|Fb"),
        ("a|Fb", "x", "a|b"),
        ("a|Fb", "r!", "a|!b"),
    ] {
        let vim = after(&family(before), keys);
        assert_eq!(show(&vim), family(expected), "{before} {keys}");
    }
    let vim = start(&family("a|Fb"));
    assert_eq!(selected(&vim), FAMILY);
}

#[test]
fn what_is_yanked_can_go_to_the_clipboard() {
    let mut vim = start("|hello world");
    let effects = press(&mut vim, "\"+yiw");
    assert_eq!(effects, [Effect::Copy("hello".to_owned())]);
    assert_eq!(vim.register().text, "hello");
    assert!(!vim.register().is_lines);
    assert_eq!(press(&mut vim, "yiw"), []);
}

#[test]
fn insert_mode_ends_a_step_back() {
    let mut vim = start_in("ab|", Mode::Insert);
    assert!(!vim.feed("j").is_taken, "typing is up to the field");
    assert_eq!(vim.feed("<Esc>").effects, [Effect::Mode(Mode::Normal)]);
    assert_eq!(show(&vim), "a|b");
    let mut vim = start_in("|ab", Mode::Insert);
    vim.feed("<C-[>");
    assert_eq!((show(&vim), vim.mode()), ("|ab".to_owned(), Mode::Normal));
}

#[test]
fn changes_are_undone_and_done_again() {
    let mut vim = start("|one two three");
    for (keys, text) in [
        ("dwdw", "three"),
        ("u", "two three"),
        ("u", "one two three"),
        ("u", "one two three"),
        ("<C-r>", "two three"),
        ("<C-r><C-r>", "three"),
        ("2u", "one two three"),
        // Another change: what was undone is gone.
        ("x", "ne two three"),
        ("<C-r>", "ne two three"),
    ] {
        press(&mut vim, keys);
        assert_eq!(vim.text(), text, "{keys}");
    }
}

#[test]
fn a_command_and_what_is_typed_are_one_step() {
    let mut vim = after("one |two", "cwthree<Esc>");
    assert_eq!(vim.text(), "one three");
    press(&mut vim, "u");
    assert_eq!(vim.text(), "one two");

    let mut vim = start_in("|", Mode::Insert);
    press(&mut vim, "hello<Esc>u");
    assert_eq!(vim.text(), "");

    let mut vim = after("one |two three", "cwX<Esc>w.");
    assert_eq!(vim.text(), "one X X");
    press(&mut vim, "u");
    assert_eq!(vim.text(), "one X three");
}

#[test]
fn a_selection_grows_with_motions_and_objects() {
    for (before, keys, expected) in [
        ("one |two three", "ve", "two"),
        ("one |two three", "veo", "two"),
        ("one tw|o three", "vb", "two"),
        ("say \"he|llo\" ok", "vi\"", "hello"),
        ("f(a, |b)", "va(", "(a, b)"),
        ("a|b\ncd", "V", "ab"),
    ] {
        let vim = after(before, keys);
        assert_eq!(selected(&vim), expected, "{before:?} {keys}");
    }
    let mut vim = after("a|b\ncd", "V");
    for (key, mode) in [
        ("v", Mode::Visual),
        ("V", Mode::VisualLine),
        ("V", Mode::Normal),
    ] {
        press(&mut vim, key);
        assert_eq!(vim.mode(), mode);
    }
    assert_eq!(Mode::VisualLine.label(), "V-LINE");
}

#[test]
fn an_empty_line_at_the_end_of_a_selection_is_part_of_it() {
    all(&[
        ("|a\nb\n\nc", "VjjdP", "|a\nb\n\nc"),
        ("|a\n\nb", "Vjd", "|b"),
        ("|a\n\nb\nc", "VjJ", "|a\nb\nc"),
        ("a\n|b\n", "Vjd", "|a"),
        ("a\n|b\n", "VGd", "|a"),
        ("a\nb\n|", "Vkd", "|a"),
        ("a\n|b\n", "vjD", "|a"),
        ("a\n|b\n", "Vjcx", "a\nx|"),
        ("|x\nb\n", "yyjVjp", "x\n|x"),
        ("|a\nb\nc\n", "VGJ", "a b |c"),
    ]);
}

#[test]
fn a_selection_changes_places_with_the_register() {
    let mut vim = after("|one two", "yiwwviwp");
    assert_eq!(vim.text(), "one one");
    assert_eq!(vim.register().text, "two");
    press(&mut vim, "u");
    assert_eq!(vim.text(), "one two");
}

#[test]
fn the_cursor_is_a_block() {
    for (marked, block) in [("ab|", (1, 2)), ("|", (0, 0)), ("a\n|\nb", (2, 2))] {
        assert_eq!(start(marked).selection(), block, "{marked:?}");
    }
}

#[test]
fn what_happens_in_the_field_is_adopted() {
    let mut vim = start("abc|");
    vim.sync("abcdef", 1, 1);
    assert_eq!(show(&vim), "a|bcdef");
    let (start_of, end) = vim.selection();
    press(&mut vim, "2");
    vim.sync("abcdef", start_of, end);
    assert_eq!(vim.pending(), ["2"], "nothing happened there");

    let mut vim = start("|hello world");
    vim.sync("hello world", 6, 11);
    assert_eq!((vim.mode(), vim.selection()), (Mode::Visual, (6, 11)));
    vim.sync("hello world", 3, 3);
    assert_eq!((vim.mode(), vim.selection()), (Mode::Normal, (3, 4)));
}

#[test]
fn a_host_can_begin_to_type() {
    for (place, expected) in [
        (Place::Cursor, "a|bc"),
        (Place::After, "ab|c"),
        (Place::End, "abc|"),
        (Place::Start, "|abc"),
    ] {
        let mut vim = start("a|bc");
        vim.enter_insert(place, None);
        assert_eq!((show(&vim).as_str(), vim.mode()), (expected, Mode::Insert));
    }
}

#[test]
fn enter_and_escape_are_for_the_host() {
    let mut vim = start("|hi");
    assert_eq!(press(&mut vim, "<CR>"), [Effect::Submit]);
    assert_eq!(press(&mut vim, "<Esc>"), [Effect::Escape]);
    assert_eq!(press(&mut vim, "d<Esc>"), [], "it only cancels the command");
    assert!(vim.pending().is_empty());

    let mut vim = start("a|bc");
    assert_eq!(press(&mut vim, "<S-CR>"), []);
    assert_eq!((show(&vim).as_str(), vim.mode()), ("a\n|bc", Mode::Normal));
    press(&mut vim, "u");
    assert_eq!(show(&vim), "a|bc");
}

#[test]
fn a_new_mode_is_told() {
    for (keys, mode) in [("i", Mode::Insert), ("v", Mode::Visual)] {
        assert_eq!(press(&mut start("|hi"), keys), [Effect::Mode(mode)]);
    }
}

#[test]
fn unknown_keys_are_given_back() {
    let mut vim = start("|hi");
    vim.feed("g");
    assert_eq!(vim.pending(), ["g"]);
    let fed = vim.feed("t");
    assert_eq!(
        (fed.is_taken, fed.unknown),
        (true, vec!["g".to_owned(), "t".to_owned()])
    );
    // What would type or paste something is taken all the same.
    for (key, is_taken) in [
        (" ", true),
        ("<C-v>", true),
        ("<C-k>", false),
        ("<Tab>", false),
    ] {
        assert_eq!(vim.feed(key).is_taken, is_taken, "{key}");
    }
}

#[derive(Deserialize)]
struct Golden {
    /// The keys.
    input: String,
    /// What they make of each of the texts.
    output: Vec<String>,
}

/// Many keys at many places, as the TypeScript answers them.
#[test]
fn it_does_what_the_typescript_does() {
    let texts: Vec<String> = serde_json::from_str(include_str!("golden/texts.json")).unwrap();
    let answers: Vec<Golden> = serde_json::from_str(include_str!("golden/keys.json")).unwrap();
    let mut wrong = Vec::new();
    for Golden { input, output } in &answers {
        assert_eq!(output.len(), texts.len());
        for (text, expected) in texts.iter().zip(output) {
            // It leaves out an empty line at the end of what is selected.
            if text.contains("|\nend") && matches!(input.as_str(), "Vbd" | "Vbc" | "Vbp") {
                continue;
            }
            let mut vim = start(text);
            let effects = press(&mut vim, input);
            let register = vim.register();
            let answer = format!(
                "{} {} {:?} {}{} {}",
                show(&vim),
                vim.mode().label(),
                vim.selection(),
                register.text,
                if register.is_lines { "/" } else { "" },
                effects.len(),
            );
            if answer != *expected {
                wrong.push(format!("{text:?} {input}: {answer:?}, not {expected:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of them:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(20)].join("\n")
    );
}
