//! What Vim's keys do in the app, and the help about them.

use snowdrop_core::commands::key_layer::{KeyHelpGroup, KeyHelpItem};
use snowdrop_core::commands::{
    core_ids as core, format_key_token, message_ids as message, navigation_ids as navigation,
    parse_key_sequence,
};
use snowdrop_vim::Place;

pub const TOGGLE_NOTIFICATIONS: &str = "core.toggleNotifications";
const OPEN_PLUGINS: &str = "core.settings.plugins";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Run(&'static str),
    /// Goes to the composer, to type there.
    Insert(Place),
    /// Runs a command that goes to the composer, to type there.
    RunIntoInsert(&'static str),
    ToggleNotifications,
}

#[derive(Clone, Copy, Debug)]
pub struct NavBinding {
    pub keys: &'static str,
    pub does: Does,
    pub is_countable: bool,
    /// Not only on the messages, or with the focus nowhere, but also in a composer in Normal mode:
    /// it edits no text.
    pub is_in_composer: bool,
    /// Also on buttons and in lists.
    pub is_on_controls: bool,
}

/// Can be repeated: "5j".
const fn times(keys: &'static str, command: &'static str) -> NavBinding {
    NavBinding {
        is_countable: true,
        ..once(keys, command)
    }
}

const fn once(keys: &'static str, command: &'static str) -> NavBinding {
    does(keys, Does::Run(command))
}

const fn does(keys: &'static str, does: Does) -> NavBinding {
    NavBinding {
        keys,
        does,
        is_countable: false,
        is_in_composer: false,
        is_on_controls: false,
    }
}

const fn insert(keys: &'static str, place: Place) -> NavBinding {
    also_on_controls(does(keys, Does::Insert(place)))
}

const fn also_on_controls(binding: NavBinding) -> NavBinding {
    NavBinding {
        is_on_controls: true,
        ..binding
    }
}

const fn also_in_composer(binding: NavBinding) -> NavBinding {
    NavBinding {
        is_in_composer: true,
        ..binding
    }
}

pub static BINDINGS: &[NavBinding] = &[
    times("j", message::NEXT),
    times("k", message::PREV),
    once("gg", message::FIRST),
    once("G", message::LAST),
    also_in_composer(times("<C-d>", message::HALF_PAGE_DOWN)),
    also_in_composer(times("<C-u>", message::HALF_PAGE_UP)),
    also_in_composer(times("<C-e>", message::LINE_DOWN)),
    also_in_composer(times("<C-y>", message::LINE_UP)),
    once("zz", message::CENTER),
    once("zt", message::TO_TOP),
    once("zb", message::TO_BOTTOM),
    // From a space with no chat open, too: the focus is on its tile then, or on a row.
    also_on_controls(times("J", core::NEXT_CONVERSATION)),
    also_on_controls(times("K", core::PREV_CONVERSATION)),
    also_on_controls(also_in_composer(times("]u", core::NEXT_UNREAD))),
    also_on_controls(also_in_composer(times("[u", core::PREV_UNREAD))),
    also_on_controls(also_in_composer(times("gt", navigation::NEXT_SPACE))),
    also_on_controls(also_in_composer(times("gT", navigation::PREV_SPACE))),
    also_in_composer(once("/", navigation::OPEN_SEARCH)),
    also_in_composer(once(":", navigation::COMMAND_PALETTE)),
    also_in_composer(once("?", core::SHORTCUT_HELP)),
    once("m", core::TOGGLE_MEMBER_LIST),
    insert("i", Place::Cursor),
    insert("a", Place::After),
    insert("I", Place::Start),
    insert("A", Place::End),
    insert("gi", Place::End),
    once("o", message::OPEN),
    does("r", Does::RunIntoInsert(message::REPLY)),
    once("e", message::EDIT),
    once("+", message::REACT),
    once("yy", message::COPY_TEXT),
    once("Y", message::COPY_MARKDOWN),
    once("dd", message::DELETE),
    once("p", message::PIN),
    also_in_composer(once("<leader>s", core::OPEN_SETTINGS)),
    also_in_composer(once("<leader>k", core::QUICK_SWITCHER)),
    also_in_composer(does("<leader>n", Does::ToggleNotifications)),
    also_in_composer(once("<leader>p", OPEN_PLUGINS)),
];

type Rows = &'static [(&'static str, &'static str)];

const FOCUS: &str = "Focus the composer";

/// Keys, and others for the same after a "|", with what they do.
static HELP: &[(&str, Rows)] = &[
    (
        "Vim · Navigation",
        &[
            ("j|k", "Next / previous message (counts: 5j)"),
            ("gg|G", "First message / latest message"),
            ("<C-d>|<C-u>", "Half a page down / up"),
            ("<C-e>|<C-y>", "Scroll one line down / up"),
            ("zz", "Centre the focused message"),
            ("zt|zb", "Focused message to the top / bottom"),
            ("J|K", "Next / previous conversation (counts: 3J)"),
            ("]u|[u", "Next / previous unread conversation"),
            ("gt|gT", "Next / previous space"),
            ("i|a|I|A", FOCUS),
            (
                "gi",
                "Focus the composer, caret at the end of the draft (works from anywhere)",
            ),
            (
                "<Esc>",
                "Clear a pending key sequence, or back to the message list from anywhere",
            ),
        ],
    ),
    (
        "Vim · Focused message",
        &[
            ("r", "Reply"),
            ("e", "Edit (your own)"),
            ("+", "React"),
            ("o", "Open attachment, or the quoted message"),
            ("yy", "Copy text"),
            ("Y", "Copy as Markdown"),
            ("dd", "Delete (asks first)"),
            ("p", "Pin / unpin (asks first)"),
        ],
    ),
    (
        "Vim · App",
        &[
            ("/", "Search in conversation"),
            (":", "Command palette"),
            ("?", "Keyboard shortcuts"),
            ("m", "Toggle member list"),
            ("<leader>s", "Settings"),
            ("<leader>k", "Quick switcher"),
            ("<leader>n", "Toggle desktop notifications"),
            ("<leader>p", "Plugins"),
        ],
    ),
];

/// What a composer has once the user wants it edited this way.
static COMPOSER_HELP: &[(&str, Rows)] = &[
    (
        "Vim · Composer (Normal mode)",
        &[
            (
                "<Esc>|<C-[>",
                "Leave Insert / Visual mode; again on an empty draft: back to messages",
            ),
            ("<CR>", "Send"),
            ("<S-CR>", "New line"),
            (
                "i|a|I|A|o|O",
                "Insert before / after / line start / line end / new line",
            ),
            ("h|j|k|l", "Left / down / up / right"),
            ("w|b|e|W|B|E", "Word motions"),
            ("0|^|$", "Line start / first character / line end"),
            ("gg|G", "First / last line"),
            ("f|t|F|T", "Find a character (; and , repeat)"),
            ("%", "Matching bracket"),
            (
                "d|c|y",
                "Delete / change / yank + motion or text object (iw, a\", i(…)",
            ),
            ("dd|cc|yy", "Whole line"),
            ("D|C|Y", "To line end / to line end / line"),
            ("x|X|s|S|r", "Delete, substitute, replace a character"),
            ("~|J", "Toggle case / join lines"),
            ("p|P", "Put after / before"),
            ("u|<C-r>|.", "Undo / redo / repeat last change"),
            ("\"+y", "Yank to the system clipboard"),
            ("v|V", "Visual / Visual Line mode"),
        ],
    ),
    (
        "Vim · Visual mode",
        &[
            ("d|c|y", "Delete / change / yank the selection"),
            (">|<", "Indent / outdent"),
            ("~|u|U", "Toggle case / lower / upper"),
            ("o", "Other end of the selection"),
            ("iw|i\"|i(", "Select a text object"),
        ],
    ),
];

/// The keys of the leader are those the user set. `has_modes`: composers are edited by Vim's keys.
pub fn help(leader: &str, has_modes: bool) -> Vec<KeyHelpGroup> {
    let shown = |keys: &str| {
        let tokens = parse_key_sequence(keys, leader);
        let tokens: Vec<_> = tokens.iter().map(|token| format_key_token(token)).collect();
        tokens.join(" ")
    };
    let group = |(title, rows): &(&str, Rows)| KeyHelpGroup {
        title: (*title).to_owned(),
        items: rows
            .iter()
            .map(|(keys, title)| KeyHelpItem {
                keys: keys.split('|').map(shown).collect::<Vec<_>>().join("|"),
                title: match *title {
                    FOCUS if has_modes => format!("{FOCUS} in Insert mode"),
                    title => title.to_owned(),
                },
            })
            .collect(),
    };
    let modes = if has_modes { COMPOSER_HELP } else { &[] };
    HELP.iter().chain(modes).map(group).collect()
}
