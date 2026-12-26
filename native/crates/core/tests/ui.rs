//! The view state, against what the TypeScript store does.

mod common;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::store::Store;
use snowdrop_core::stores::ui::{
    ChatCover, Editing, Modal, NewToast, Place, Reveal, ScrollAnchor, ToastAction, ToastKind, Ui,
};
use snowdrop_domain::conversation::DraftMention;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

/// Which fields an operation carries depends on its `op`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Op {
    #[serde(rename = "op")]
    kind: String,
    chat: Option<ConversationId>,
    msg: Option<MessageId>,
    source: Option<MessageId>,
    space: Option<String>,
    open: Option<bool>,
    on: bool,
    #[serde(rename = "type")]
    modal: Option<String>,
    text: String,
    label: String,
    url: String,
    offset: f64,
    n: usize,
    seq: Option<Seq>,
    percent: u32,
}

fn place(name: &str) -> Place {
    match name {
        "home" => Place::Home,
        id => Place::Space(id.into()),
    }
}

fn place_name(place: &Place) -> String {
    match place {
        Place::Home => "home".to_owned(),
        Place::Space(id) => id.as_str().to_owned(),
    }
}

fn chats() -> [ConversationId; 3] {
    ["group:a", "group:b", "dm:c"].map(|id| ConversationId::parse(id).expect("an id"))
}

fn message(chat: &ConversationId, id: &MessageId) -> Rc<Message> {
    Rc::new(
        serde_json::from_value(serde_json::json!({
            "id": id, "conversationId": chat, "authorId": "x", "sentAt": 1, "receivedAt": 1,
            "body": "", "ranges": [], "attachments": [], "reactions": [], "status": "read",
            "kind": "normal"
        }))
        .expect("a message"),
    )
}

fn apply(ui: &Store<Ui>, covers: &mut Vec<ChatCover>, o: &Op) {
    let chat = || o.chat.clone().expect("a chat");
    let there = || o.space.as_deref().map(place);
    match o.kind.as_str() {
        "cover" => covers.push(ChatCover::new(ui)),
        "uncover" => {
            if !covers.is_empty() {
                drop(covers.remove(o.n % covers.len()));
            }
        }
        _ => ui.update(|ui| match o.kind.as_str() {
            "select" => ui.select_conversation(&chat(), there()),
            "selectSpace" => ui.select_place(there().expect("a space")),
            "remember" => ui.remember_conversation(&chat(), there().expect("a space")),
            "deselect" => ui.forget_conversation(&chat()),
            "members" => match o.open {
                Some(open) => ui.set_member_list_open(open),
                None => ui.toggle_member_list(),
            },
            "modal" => ui.open_modal(match o.modal.as_deref() {
                Some("settings") => Modal::Settings { page: None },
                _ => Modal::Shortcuts,
            }),
            "closeModal" => ui.close_modal(),
            "reveal" => {
                let reveal = Reveal {
                    chat: chat(),
                    message: o.msg.clone().expect("a message"),
                };
                ui.request_reveal(reveal, there());
            }
            "clearReveal" => ui.clear_reveal(),
            "reply" => {
                let source = o.source.as_ref().map(|id| message(&chat(), id));
                ui.set_reply(&chat(), o.msg.clone(), source);
            }
            "edit" => ui.start_edit(&chat(), o.msg.as_ref().expect("a message")),
            "stopEdit" => ui.stop_edit(),
            "closeKeeping" => ui.close_edit_keeping_draft(),
            "draft" => ui.set_edit_draft(o.text.clone()),
            "mentions" => ui.set_edit_mentions(vec![DraftMention {
                id: ContactId::from("x"),
                label: o.label.clone(),
            }]),
            "preview" => ui.dismiss_edit_preview(o.url.clone()),
            "anchor" => ui.set_scroll_anchor(
                &chat(),
                o.msg.clone().map(|message| ScrollAnchor {
                    message,
                    offset: o.offset,
                    at_bottom: false,
                }),
            ),
            "focus" => ui.set_window_focused(o.on),
            "marker" => ui.set_unread_marker(&chat(), o.seq),
            "scrolled" => ui.set_scrolled_up(&chat(), o.on),
            "signingOut" => ui.set_signing_out(o.on),
            "relinking" => ui.set_relinking(o.on),
            "themes" => ui.set_themes_open(o.on),
            "archive" => ui.set_archive_open_in(there()),
            "forget" => ui.forget_space(&o.space.as_deref().expect("a space").into()),
            "toast" => {
                ui.push_toast(toast(&o.text));
            }
            "dismiss" => {
                let toasts = ui.toasts();
                if let Some(id) = toasts.get(o.n % toasts.len().max(1)).map(|t| t.id) {
                    ui.dismiss_toast(id);
                }
            }
            "zoom" => ui.show_zoom_notice(o.percent),
            "hideZoom" => ui.hide_zoom_notice(),
            other => panic!("unknown operation {other}"),
        }),
    }
}

fn toast(text: &str) -> NewToast {
    NewToast {
        message: text.to_owned(),
        kind: ToastKind::Info,
        source: "core".to_owned(),
        action: None,
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct Edit {
    chat: ConversationId,
    msg: MessageId,
    draft: Option<String>,
    mentions: Option<Vec<String>>,
    preview: Option<String>,
    session: u64,
}

fn edit(e: &Editing) -> Edit {
    Edit {
        chat: e.chat.clone(),
        msg: e.message.clone(),
        draft: e.draft.clone(),
        mentions: e
            .mentions
            .as_ref()
            .map(|m| m.iter().map(|m| m.label.clone()).collect()),
        preview: e.dismissed_preview.clone(),
        session: e.session.0,
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct ChatSeen {
    reply: Option<MessageId>,
    source: Option<MessageId>,
    parked: Option<Edit>,
    anchor: Option<(MessageId, f64)>,
    marker: Option<Seq>,
    scrolled: bool,
    viewing: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools, reason = "as the recording has them")]
struct Seen {
    space: String,
    open: std::collections::BTreeMap<String, ConversationId>,
    members: bool,
    modal: Option<String>,
    reveal: Option<(ConversationId, MessageId)>,
    editing: Option<Edit>,
    themes: bool,
    signing_out: bool,
    relinking: bool,
    archive: Option<String>,
    zoom: Option<(u32, u64)>,
    toasts: Vec<(u64, String)>,
    covered: bool,
    chats: Vec<ChatSeen>,
    drafts: Vec<Edit>,
}

fn seen(ui: &Ui) -> Seen {
    let mut drafts: Vec<&Editing> = chats().iter().flat_map(|c| ui.parked_drafts(c)).collect();
    drafts.sort_by_key(|e| format!("{}|{}", e.chat.as_ref(), e.message));
    Seen {
        space: place_name(ui.place()),
        open: ["home", "s1", "s2"]
            .iter()
            .filter_map(|p| Some(((*p).to_owned(), ui.open_in(&place(p))?.clone())))
            .collect(),
        members: ui.member_list_open(),
        modal: ui.modal().map(|m| {
            if m.is_full_screen() {
                "settings".to_owned()
            } else {
                "shortcuts".to_owned()
            }
        }),
        reveal: ui.reveal().map(|r| (r.chat.clone(), r.message.clone())),
        editing: ui.editing().map(edit),
        themes: ui.themes_open(),
        signing_out: ui.signing_out(),
        relinking: ui.relinking(),
        archive: ui.archive_open_in().map(place_name),
        zoom: ui.zoom_notice().map(|z| (z.percent, z.id)),
        toasts: ui
            .toasts()
            .iter()
            .map(|t| (t.id.0, t.message.clone()))
            .collect(),
        covered: ui.chat_covered(),
        chats: chats()
            .iter()
            .map(|c| ChatSeen {
                reply: ui.reply(c).map(|r| r.to.clone()),
                source: ui
                    .reply(c)
                    .and_then(|r| r.source.as_ref())
                    .map(|m| m.id.clone()),
                parked: ui.parked_edit(c).map(edit),
                anchor: ui.scroll_anchor(c).map(|a| (a.message.clone(), a.offset)),
                marker: ui.unread_marker(c),
                scrolled: ui.scrolled_up(c),
                viewing: ui.viewing(c),
            })
            .collect(),
        drafts: drafts.into_iter().map(edit).collect(),
    }
}

#[test]
fn the_view_state_changes_as_the_typescript_one_does() {
    common::replay("stores_ui", |run: &Vec<Op>| {
        let ui = Store::new(Ui::default());
        let mut covers = Vec::new();
        run.iter()
            .map(|o| {
                apply(&ui, &mut covers, o);
                seen(&ui.get())
            })
            .collect::<Vec<_>>()
    });
}

#[test]
fn a_cover_uncovers_when_dropped_and_is_heard() {
    let ui = Store::new(Ui::default());
    let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = Rc::clone(&heard);
    let _watch = ui.watch(Ui::chat_covered, move |c| into.borrow_mut().push(*c));
    let first = ChatCover::new(&ui);
    let second = ChatCover::new(&ui);
    drop(first);
    assert!(ui.get().chat_covered());
    drop(second);
    assert_eq!(*heard.borrow(), [false, true, false]);
}

#[test]
fn a_toast_runs_its_action() {
    let mut ui = Ui::default();
    let ran = Rc::new(std::cell::Cell::new(false));
    let into = Rc::clone(&ran);
    ui.push_toast(NewToast {
        action: Some(ToastAction {
            label: "Undo".to_owned(),
            run: Rc::new(move || into.set(true)),
        }),
        ..toast("Archived")
    });
    let action = ui.toasts()[0].action.as_ref().expect("an action");
    (action.run)();
    assert!(ran.get());
}
