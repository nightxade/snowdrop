//! The app put together: what the parts do for each other.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;
use std::time::Duration;

use common::{Disk, Fixture, NOW};
use snowdrop_app::Parts;
use snowdrop_app::commands::mark_all_read;
use snowdrop_app::old_app::keep_records;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{
    Event, Feature, FileData, IdentityTrust, OutgoingFile, PhoneAnswer, SendResult,
};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::records::{Records, load};
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::stores::session::{Phase, Session};
use snowdrop_core::stores::settings::SettingsSchema;
use snowdrop_core::stores::spaces::SpaceInput;
use snowdrop_core::stores::ui::{Modal, Place};
use snowdrop_core::testing::contact;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{ConnectionStatus, Conversation, MuteState};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message::{Attachment, MessageStatus};
use snowdrop_domain::{ContactId, ConversationId, Message, Seq};
use snowdrop_theme::engine::Shell;

const DEMO_LOCAL: &str = "snowdrop.local:demo";
const DEMO_SPACES: &str = "snowdrop.spaces:demo";

/// A disk on which the other connection was chosen.
fn linked(account: Option<&str>) -> Rc<Disk> {
    let account = account.map_or("null".to_owned(), |a| format!("\"{a}\""));
    let connection = format!(r#"{{"backend":"signal-cli","account":{account}}}"#);
    let disk = Rc::new(Disk::default());
    let record = format!(r#"{{"v":2,"data":{{"connection":{connection}}}}}"#);
    disk.set("snowdrop.settings", &record).unwrap();
    disk
}

fn phase(f: &Fixture) -> Phase {
    f.app.stores.session.get().phase()
}

fn space_names(f: &Fixture) -> Vec<String> {
    let spaces = f.app.spaces.get();
    spaces.data().all().map(|s| s.name.clone()).collect()
}

fn new_space(f: &Fixture, name: &str) {
    let input = SpaceInput {
        name,
        emoji: None,
        hue: None,
        chats: &[],
    };
    f.app.spaces.update(|s| s.create_space(&input));
}

fn note(f: &Fixture, who: &str, note: &str) {
    let local = &f.app.stores.local;
    local.update(|l| l.set_note(&ContactId::from(who), note));
}

// Starting

#[test]
fn the_demo_starts_with_its_chats_and_spaces() {
    let mut f = Fixture::new();
    assert_eq!(phase(&f), Phase::Ready);
    assert_eq!(f.app.stores.conversations.get().all().count(), 24);
    assert_eq!(space_names(&f).len(), 3);
    assert!(f.disk.get(DEMO_SPACES).is_some());
    assert!(f.disk.get("snowdrop.spaces").is_none());

    // Things happen in it, unless the user does not want that.
    let latest = |f: &Fixture| {
        let conversations = f.app.stores.conversations.get();
        conversations.all().map(|c| c.last_activity_at).max()
    };
    let before = latest(&f);
    f.advance(60_000);
    assert!(latest(&f) > before);
    let settings = &f.app.stores.settings;
    settings.update(|s| s.connection.mock_liveliness = false);
    assert!(!f.demo().is_lively());

    f.app
        .stores
        .settings
        .update(|s| s.connection.mock_liveliness = true);
    f.close();
    assert!(!f.demo().is_lively());
    assert_eq!(f.app.stores.session.get().link(), ConnectionStatus::Offline);
}

#[test]
fn without_a_folder_for_them_all_settings_are_records() {
    let disk = Rc::new(Disk::default());
    let start = || {
        let without = |parts: &mut Parts| parts.config = None;
        Fixture::changed(Rc::clone(&disk), Rc::default(), Duration::ZERO, without)
    };
    let mut f = start();
    f.app.stores.settings.update(|s| {
        s.behaviour.close_to_tray = false;
        s.connection.mock_liveliness = false;
    });
    f.close();
    let settings = start().app.stores.settings.get().clone();
    assert!(!settings.behaviour.close_to_tray);
    assert!(!settings.connection.mock_liveliness);
}

#[test]
fn safe_mode_is_told() {
    let safe = |parts: &mut Parts| parts.is_safe = true;
    let f = Fixture::changed(Rc::default(), Rc::default(), Duration::ZERO, safe);
    let ui = f.app.stores.ui.get();
    let told: Vec<_> = ui.toasts().iter().map(|toast| &toast.message).collect();
    let off = "Safe mode: imported themes, Custom CSS and plugins are off until you open Snowdrop \
               normally again.";
    assert_eq!(told, [off]);
}

#[test]
fn spaces_the_user_deleted_do_not_come_back() {
    let mut f = Fixture::new();
    let ids: Vec<_> = f.app.spaces.get().data().ordered_ids().cloned().collect();
    for id in ids {
        f.app.spaces.update(|s| s.delete_space(&id));
    }
    f.close();
    let mut again = Fixture::on(Rc::clone(&f.disk));
    again.start().unwrap();
    assert!(space_names(&again).is_empty());
}

#[test]
fn a_connection_that_is_not_there_any_more_reads_as_none_chosen() {
    let disk = Rc::new(Disk::default());
    let record = r#"{"v":2,"data":{"connection":{"backend":"gone"}}}"#;
    disk.set("snowdrop.settings", record).unwrap();
    let f = Fixture::on(disk);
    assert_eq!(f.app.stores.settings.get().connection.backend, None);
    assert_eq!(f.app.app().backend.kind(), "mock");
}

#[test]
fn a_failed_start_can_be_tried_again_and_what_follows_a_connect_happens_once() {
    let mut f = Fixture::on(linked(Some("me")));
    f.fake.relinkable.set(true);
    let down = Error::new(ErrorKind::Unreachable, "");
    f.fake.connect.once(Err(down));
    assert_eq!(f.start().unwrap_err().kind, ErrorKind::Unreachable);
    assert_eq!(phase(&f), Phase::Failed);

    // The button in the window goes to the sync itself.
    f.wait(|app| async move {
        app.sync.start().await.unwrap();
        app.sync.settled().await;
    });
    assert_eq!(phase(&f), Phase::Ready);
    f.fake.take_asked();
    f.start().unwrap();
    f.start().unwrap();
    assert!(f.fake.take_asked().is_empty());
}

#[test]
fn a_history_that_signing_out_left_is_cleared_before_connecting() {
    let mut f = Fixture::on(linked(Some("me")));
    let count = |f: &mut Fixture| {
        f.wait(|app| {
            let chat = ConversationId::group("walks");
            app.app().archive.run(move |h| h.count(&chat))
        })
        .unwrap()
    };
    let left_over = Message {
        conversation_id: ConversationId::group("walks"),
        ..snowdrop_core::testing::message("bo", 1)
    };
    f.wait(|app| {
        app.app()
            .archive
            .run(move |h| h.upsert(left_over, |_, new| new))
    })
    .unwrap();
    assert_eq!(count(&mut f), 1);
    f.wait(|app| async move { app.set_pending_history_clear(true).await })
        .unwrap();
    let down = Error::new(ErrorKind::NoAccount, "");
    f.fake.connect.once(Err(down));
    f.start().unwrap_err();
    assert_eq!(count(&mut f), 0);
    assert!(f.disk.get("snowdrop.pendingHistoryClear").is_none());
}

#[test]
fn a_history_that_cannot_be_cleared_does_not_keep_the_app_from_starting() {
    let disk = Rc::new(Disk::default());
    disk.set("snowdrop.pendingHistoryClear", "1").unwrap();
    let mut f = Fixture::on(disk);
    f.app.app().archive.script([Step::Fail]);
    f.start().unwrap();
    assert_eq!(phase(&f), Phase::Ready);
    assert!(f.disk.get("snowdrop.pendingHistoryClear").is_some());
}

// Whose data it is

#[test]
fn the_demo_and_an_account_do_not_share_spaces() {
    let mut demo = Fixture::new();
    demo.close();
    let disk = Rc::clone(&demo.disk);
    let settings = linked(None).get("snowdrop.settings").unwrap();
    let demo_settings = disk.get("snowdrop.settings");
    disk.set("snowdrop.settings", &settings).unwrap();

    let mut f = Fixture::on(Rc::clone(&disk));
    f.start().unwrap();
    f.found_account("me");
    assert!(space_names(&f).is_empty());
    f.close();

    match demo_settings {
        Some(text) => disk.set("snowdrop.settings", &text).unwrap(),
        None => disk.remove("snowdrop.settings").unwrap(),
    }
    let mut again = Fixture::on(disk);
    again.start().unwrap();
    assert_eq!(space_names(&again).len(), 3);
}

#[test]
fn what_happened_before_the_account_was_known_goes_to_it() {
    let mut f = Fixture::on(linked(None));
    new_space(&f, "Before");
    note(&f, "bo", "before linking");
    f.advance(1000);
    assert!(f.disk.get("snowdrop.local:signal-cli:pending").is_some());
    f.start().unwrap();
    f.found_account("me");

    let own_settings = || {
        let known = SettingsSchema::default();
        load(&*f.disk, &known).data.connection.account
    };
    assert_eq!(own_settings().as_deref(), Some("me"));
    assert_eq!(space_names(&f), ["Before"]);
    let keys = f.disk.keys();
    assert!(!keys.iter().any(|key| key.contains("pending")), "{keys:?}");
    let stored = |base: &str| f.disk.get(&format!("{base}:signal-cli:me")).unwrap();
    assert!(stored("snowdrop.spaces").contains("Before"));
    assert!(stored("snowdrop.local").contains("before linking"));

    // What changes from now on is the account's, and the placeholder stays gone.
    new_space(&f, "After");
    note(&f, "cy", "after linking");
    f.app.flush();
    assert!(stored("snowdrop.spaces").contains("After"));
    assert!(stored("snowdrop.local").contains("after linking"));
    let keys = f.disk.keys();
    assert!(!keys.iter().any(|key| key.contains("pending")), "{keys:?}");
}

#[test]
fn the_account_in_the_desktop_settings_is_used_until_the_connection_tells() {
    let disk = Rc::new(Disk::default());
    let connection = r#"{"backend":"signal-cli","desktop":{"account":"me"}}"#;
    let record = format!(r#"{{"v":2,"data":{{"connection":{connection}}}}}"#);
    disk.set("snowdrop.settings", &record).unwrap();
    let f = Fixture::on(disk);
    new_space(&f, "Mine");
    assert!(f.disk.get("snowdrop.spaces:signal-cli:me").is_some());
}

#[test]
fn what_an_account_has_already_is_joined_with_what_came_before_it_was_known() {
    let disk = linked(Some("me"));
    let mut f = Fixture::on(Rc::clone(&disk));
    new_space(&f, "Stored");
    note(&f, "ana", "stored");
    f.close();
    disk.set(
        "snowdrop.settings",
        &linked(None).get("snowdrop.settings").unwrap(),
    )
    .unwrap();

    let f = Fixture::on(disk);
    new_space(&f, "Before");
    note(&f, "bo", "before");
    assert_eq!(space_names(&f), ["Before"]);
    f.found_account("me");
    let mut names = space_names(&f);
    names.sort();
    assert_eq!(names, ["Before", "Stored"]);
    let local = f.app.stores.local.get();
    let noted = ["ana", "bo"].map(|who| local.note(&who.into()).to_owned());
    assert_eq!(noted, ["stored", "before"]);
}

// Saving

#[test]
fn a_draft_is_saved_after_a_pause_and_the_rest_at_once() {
    let mut f = Fixture::new();
    f.advance(1000);
    let chat = f.annika();
    f.app.stores.local.update(|l| l.set_draft(&chat, "hel"));
    f.advance(399);
    assert!(!f.disk.get(DEMO_LOCAL).unwrap().contains("hel"));
    f.advance(1);
    assert!(f.disk.get(DEMO_LOCAL).unwrap().contains("hel"));
    f.app
        .stores
        .settings
        .update(|s| s.connection.daemon_url = "http://127.0.0.1:1".into());
    let settings = f.disk.get("snowdrop.settings").unwrap();
    assert!(settings.contains("127.0.0.1:1"));
}

#[test]
fn settings_in_the_config_files_are_read_followed_and_written() {
    let accent = |colour: &str| format!(r#"{{"appearance":{{"accent":"{colour}"}}}}"#);
    let mut f = Fixture::configured(&[
        ("config.json", &accent("#ff0066")),
        ("custom.css", ".x { color: red; }"),
    ]);
    let settings = f.app.stores.settings.clone();
    let shown = || settings.get().appearance.accent.clone().unwrap();
    assert_eq!(shown(), "#ff0066");
    assert_eq!(settings.get().custom_css, ".x { color: red; }");
    f.config.outside("config.json", Some(&accent("#00ff66")));
    assert_eq!(shown(), "#00ff66");

    let pick = |colour: &str| settings.update(|s| s.appearance.accent = Some(colour.to_owned()));
    let is_written = |f: &Fixture, colour| f.config.text("config.json").unwrap().contains(colour);
    pick("#abcdef");
    f.wait(|app| async move { app.persist().await }).unwrap();
    assert!(is_written(&f, "#abcdef"));
    pick("#abcde0");
    f.app.flush();
    f.time.settle();
    assert!(is_written(&f, "#abcde0"));
    pick("#abcde1");
    f.close();
    assert!(is_written(&f, "#abcde1"));
    f.config.outside("config.json", Some(&accent("#000000")));
    assert_eq!(shown(), "#abcde1");
}

#[test]
fn a_bad_config_file_is_told() {
    let mut f = Fixture::configured(&[]);
    f.config.outside("config.json", Some("{ nope"));
    f.advance(1000);
    assert!(f.toasts()[0].contains("config.json"));
}

#[test]
fn erasing_leaves_the_config_folder_alone_from_then_on() {
    let mut f = Fixture::configured(&[]);
    f.app.stop_saving();
    let settings = &f.app.stores.settings;
    settings.update(|s| s.appearance.shell = Shell::Tui);
    f.advance(1000);
    f.close();
    assert!(f.config.take_calls().is_empty());
}

#[test]
fn settings_that_live_in_the_config_files_are_not_written_here() {
    let f = Fixture::new();
    f.disk.remove("snowdrop.settings").unwrap();
    f.app.stores.settings.update(|s| {
        s.appearance.shell = Shell::Tui;
        s.set_plugin_enabled("vim", true);
    });
    assert_eq!(f.disk.get("snowdrop.settings"), None);
    f.app.stores.settings.update(|s| {
        s.set_plugin_setting("vim", "leader", snowdrop_core::records::Json::from(","));
    });
    let settings = f.disk.get("snowdrop.settings").unwrap();
    assert!(settings.contains("leader") && !settings.contains("enabled"));
}

#[test]
fn the_user_is_told_once_that_nothing_can_be_saved() {
    let f = Fixture::new();
    f.disk.full.set(true);
    for name in ["One", "Two"] {
        new_space(&f, name);
    }
    f.disk.late.emit(&Error::new(ErrorKind::Io, ""));
    f.app.flush();
    let told = "Couldn’t save your changes: storage is full or blocked.";
    assert_eq!(f.toasts(), [told]);
}

#[test]
fn a_write_that_fails_later_is_told_too() {
    let f = Fixture::new();
    f.disk.late.emit(&Error::new(ErrorKind::Io, ""));
    assert_eq!(f.toasts().len(), 1);
}

#[test]
fn what_storage_refused_is_kept_and_written_once_it_can_be() {
    let mut f = Fixture::new();
    f.disk.full.set(true);
    new_space(&f, "Later");
    let persist = |f: &mut Fixture| f.wait(|app| async move { app.persist().await });
    assert_eq!(persist(&mut f).unwrap_err().kind, ErrorKind::Io);
    f.app.flush();
    assert!(!f.disk.get(DEMO_SPACES).unwrap().contains("Later"));
    f.disk.full.set(false);
    persist(&mut f).unwrap();
    assert!(f.disk.get(DEMO_SPACES).unwrap().contains("Later"));
}

#[test]
fn persisting_waits_until_it_is_really_stored() {
    let mut f = Fixture::new();
    let runtime = f.time.runtime.clone();
    f.disk
        .slow
        .replace(Some((runtime.clone(), Duration::from_secs(5))));
    let before = runtime.now();
    f.wait(|app| async move { app.persist().await }).unwrap();
    assert_eq!(runtime.now() - before, 5000);
    f.wait(|app| async move { app.set_pending_history_clear(true).await })
        .unwrap();
    assert_eq!(runtime.now() - before, 10_000);
}

#[test]
fn signing_out_drops_local_state_and_keeps_spaces_until_saving_resumes() {
    let mut f = Fixture::new();
    let (annika, other) = (f.annika(), ConversationId::group("walks"));
    let draft = |f: &Fixture, chat: &ConversationId, text: &str| {
        f.app.stores.local.update(|l| l.set_draft(chat, text));
        f.app.flush();
    };
    draft(&f, &annika, "a draft");
    f.wait(|app| async move { app.clear_account_data().await })
        .unwrap();
    assert_eq!(f.disk.get(DEMO_LOCAL), None);
    assert!(f.disk.get(DEMO_SPACES).is_some());
    draft(&f, &annika, "after signing out");
    f.advance(1000);
    assert_eq!(f.disk.get(DEMO_LOCAL), None);

    f.app.resume_saving();
    draft(&f, &other, "it went on");
    assert!(f.disk.get(DEMO_LOCAL).unwrap().contains("it went on"));
}

#[test]
fn erasing_writes_what_is_left_and_nothing_after_it() {
    let mut f = Fixture::new();
    note(&f, "bo", "last");
    f.app.stop_saving();
    assert!(f.disk.get(DEMO_LOCAL).unwrap().contains("last"));
    for key in f.disk.keys() {
        f.disk.remove(&key).unwrap();
    }
    f.wait(|app| async move { app.clear_account_data().await })
        .unwrap();
    f.app.resume_saving();
    note(&f, "bo", "after");
    new_space(&f, "After");
    f.app
        .stores
        .settings
        .update(|s| s.connection.daemon_url = "x".into());
    f.app.flush();
    f.advance(1000);
    f.close();
    assert!(f.disk.keys().is_empty(), "{:?}", f.disk.keys());
}

#[test]
fn an_account_found_while_erasing_does_not_start_the_saving_again() {
    let f = Fixture::on(linked(None));
    f.app.stop_saving();
    f.found_account("me");
    new_space(&f, "After");
    assert!(f.disk.get("snowdrop.spaces:signal-cli:me").is_none());
}

#[test]
fn closing_saves_what_waited() {
    let mut f = Fixture::new();
    note(&f, "bo", "just now");
    f.close();
    assert!(f.disk.get(DEMO_LOCAL).unwrap().contains("just now"));
}

// Commands

#[test]
fn commands_open_dialogs_and_change_settings() {
    let mut f = Fixture::new();
    let modal = |f: &Fixture| f.app.stores.ui.get().modal().cloned();
    let settings = |page: Option<&str>| Modal::Settings {
        page: page.map(str::to_owned),
    };
    let switcher = |query: Option<&str>| Modal::Switcher {
        query: query.map(str::to_owned),
    };
    for (command, expected) in [
        ("core.quickSwitcher", switcher(None)),
        ("core.commandPalette", switcher(Some(">"))),
        ("core.searchAll", Modal::SearchAll),
        ("core.newMessage", Modal::NewMessage),
        ("core.openSettings", settings(None)),
        ("core.settings.themes", settings(Some("themes"))),
        ("core.shortcutHelp", Modal::Shortcuts),
        ("core.createSpace", Modal::CreateSpace { chats: vec![] }),
        ("core.signOut", Modal::SignOut),
    ] {
        assert!(f.run(command));
        assert!(modal(&f) == Some(expected), "{command}");
    }

    let is_open = f.app.stores.ui.get().member_list_open();
    f.run("core.toggleMemberList");
    assert_eq!(f.app.stores.ui.get().member_list_open(), !is_open);
    f.run("core.toggleTuiShell");
    let shell = |f: &Fixture| f.app.stores.settings.get().appearance.shell;
    assert_eq!(shell(&f), Shell::Tui);
    f.run("core.toggleTuiShell");
    assert_eq!(shell(&f), Shell::Standard);
    let is_on = |f: &Fixture| f.app.stores.settings.get().notifications.enabled;
    let was_on = is_on(&f);
    f.run("core.toggleNotifications");
    assert_eq!(is_on(&f), !was_on);
}

#[test]
fn a_theme_command_is_there_for_each_theme_but_the_one_in_use() {
    let mut f = Fixture::new();
    let title = f
        .app
        .commands
        .get("core.theme.linen")
        .unwrap()
        .title
        .clone();
    assert_eq!(title, "Theme: Linen, light");
    assert!(f.run("core.theme.linen"));
    assert_eq!(f.app.stores.settings.get().appearance.theme_id, "linen");
    assert!(!f.run("core.theme.linen"));
}

#[test]
fn leaving_is_called_what_it_is() {
    let title = |f: &Fixture| f.app.commands.get("core.signOut").unwrap().title.clone();
    assert_eq!(title(&Fixture::on(Rc::default())), "Leave demo…");
    assert_eq!(title(&Fixture::on(linked(None))), "Sign out…");
}

#[test]
fn the_zoom_commands_work_anywhere_and_go_one_step_at_a_time() {
    let mut f = Fixture::new();
    let zoom_in = f.app.commands.get("core.zoomIn").unwrap();
    assert!(zoom_in.global && zoom_in.allow_in_inputs && !zoom_in.hidden);
    assert_eq!(zoom_in.aliases, ["Mod++", "Mod+Shift++"]);
    let mut zoom_after = |command: &str| {
        f.run(command);
        f.app.stores.settings.get().appearance.zoom.to_string()
    };
    let steps = [
        "core.zoomIn",
        "core.zoomIn",
        "core.zoomOut",
        "core.zoomReset",
    ];
    let levels = steps.map(&mut zoom_after);
    assert!(levels == ["1.1", "1.25", "1.1", "1"], "{levels:?}");
}

#[test]
fn stepping_through_the_places_goes_round() {
    let mut f = Fixture::new();
    let ids: Vec<_> = f.app.spaces.get().data().ordered_ids().cloned().collect();
    let place = |f: &Fixture| f.app.stores.ui.get().place().clone();
    f.run("core.prevSpace");
    assert_eq!(place(&f), Place::Space(ids[2].clone()));
    f.run("core.nextSpace");
    assert_eq!(place(&f), Place::Home);
    f.run("core.nextSpace");
    assert_eq!(place(&f), Place::Space(ids[0].clone()));
}

#[test]
fn a_chat_is_marked_as_read_only_when_one_is_open() {
    let mut f = Fixture::new();
    assert!(!f.run("core.markConversationRead"));
    let chat = f.annika();
    f.app
        .stores
        .local
        .update(|l| l.set_marked_unread(&chat, true));
    f.app
        .stores
        .ui
        .update(|ui| ui.select_conversation(&chat, None));
    f.app.stores.session.update(|s| s.set_catching_up(true));
    assert!(f.run("core.markConversationRead"));
    let local = f.app.stores.local.get();
    assert!(!local.conversation(&chat).unwrap().marked_unread);
    let released = f.app.stores.session.get().held_released().to_vec();
    assert_eq!(released, [chat]);
}

#[test]
fn marking_all_as_read_takes_muted_and_archived_chats_too() {
    let mut f = Fixture::new();
    let stores = f.app.stores.clone();
    let me = stores.session.get().self_id().cloned().unwrap();
    let all: Vec<_> = {
        let conversations = stores.conversations.get();
        conversations.all().map(|c| c.id.clone()).collect()
    };
    for id in &all {
        let conversations = &stores.conversations;
        conversations.update(|c| c.set_unread(id, Unread::default()));
        stores.local.update(|l| l.set_marked_unread(id, false));
    }
    let chat = ConversationId::group;
    let names = ["live", "quiet", "marked", "shelved", "read"];
    let groups = names.map(|n| Conversation::group(chat(n), n.to_owned(), vec![me.clone()]));
    stores.conversations.update(|c| c.upsert_many(groups));
    for (name, count) in [("live", 2), ("quiet", 3), ("shelved", 5)] {
        let unread = Unread { count, mentions: 0 };
        let conversations = &stores.conversations;
        conversations.update(|c| c.set_unread(&chat(name), unread));
    }
    stores.local.update(|l| {
        l.set_muted(&chat("quiet"), MuteState::Forever);
        l.set_marked_unread(&chat("marked"), true);
        l.set_archived(&chat("shelved"), true);
    });

    stores.session.update(|s| s.set_catching_up(true));
    mark_all_read(&f.time.runtime, &stores, f.app.sync.reads());
    f.time.settle();
    let mut released = stores.session.get().held_released().to_vec();
    released.sort();
    let mut expected = ["live", "quiet", "marked", "shelved"].map(chat).to_vec();
    expected.sort();
    assert_eq!(released, expected);
    assert!(
        !stores
            .local
            .get()
            .conversation(&chat("marked"))
            .unwrap()
            .marked_unread
    );
}

// The open chat

#[test]
fn reading_starts_where_it_ended_from_the_moment_a_chat_is_selected() {
    let f = Fixture::new();
    let (a, b) = (f.annika(), ConversationId::group("walks"));
    let select = |chat: &ConversationId| {
        let ui = &f.app.stores.ui;
        ui.update(|ui| ui.select_conversation(chat, None));
        ui.get().unread_marker(&a)
    };
    let read_to = |seq: i32| {
        let conversations = &f.app.stores.conversations;
        conversations.update(|c| c.set_read_cursors([(a.clone(), Seq::from(seq))]));
    };
    read_to(10);
    assert_eq!(select(&a), Some(Seq::from(10)));
    select(&b);
    // Read further meanwhile, on another device.
    read_to(42);
    assert_eq!(select(&a), Some(Seq::from(42)));
}

#[test]
fn opening_a_chat_loads_it_and_takes_off_its_unread_mark() {
    let mut f = Fixture::new();
    let (a, b) = (f.annika(), ConversationId::group("walks"));
    let mark = |f: &Fixture, on| {
        let local = &f.app.stores.local;
        local.update(|l| l.set_marked_unread(&a, on));
    };
    let is_marked = |f: &Fixture| {
        let local = f.app.stores.local.get();
        local.conversation(&a).is_some_and(|c| c.marked_unread)
    };
    let select = |f: &mut Fixture, chat: &ConversationId| {
        let ui = &f.app.stores.ui;
        ui.update(|ui| ui.select_conversation(chat, None));
        f.time.settle();
    };
    mark(&f, true);
    select(&mut f, &a);
    let shown = |f: &Fixture| {
        let messages = f.app.stores.messages.get();
        let window = messages.window(&a);
        window.map_or(0, |w| w.messages().len())
    };
    assert!(shown(&f) > 1);
    assert!(!is_marked(&f));
    // One the user makes while it is open stays.
    mark(&f, true);
    f.app.stores.ui.update(|ui| ui.set_window_focused(true));
    f.time.settle();
    assert!(is_marked(&f));
    select(&mut f, &b);
    assert!(is_marked(&f));
}

#[test]
fn a_chat_that_was_open_before_the_first_sync_loads_after_it() {
    let mut f = Fixture::new();
    let chat = f.annika();
    f.app.stores.session.update(Session::mark_stopped);
    let ui = &f.app.stores.ui;
    ui.update(|ui| ui.select_conversation(&chat, None));
    f.time.settle();
    let is_loaded = |f: &Fixture| {
        let messages = f.app.stores.messages.get();
        messages.window(&chat).is_some_and(|w| w.loaded)
    };
    assert!(!is_loaded(&f));
    f.app.stores.session.update(Session::mark_synced);
    f.time.settle();
    assert!(is_loaded(&f));
}

#[test]
fn an_open_chat_is_found_open_in_the_space_it_was_moved_to() {
    let f = Fixture::on(Rc::default());
    let (group, direct) = (
        ConversationId::group("g"),
        ConversationId::direct(&"d".into()),
    );
    f.app.stores.conversations.update(|c| {
        c.upsert(Conversation::group(group.clone(), "G", Vec::new()));
        c.upsert(Conversation {
            kind: ConversationKind::Direct,
            ..Conversation::group(direct.clone(), "D", Vec::new())
        });
    });
    let space = |name: &str, chats: &[ConversationId]| {
        let input = SpaceInput {
            name,
            emoji: None,
            hue: None,
            chats,
        };
        f.app.spaces.update(|s| s.create_space(&input))
    };
    let first = space("First", std::slice::from_ref(&group));
    let second = space("Second", &[]);
    let (ui, spaces) = (&f.app.stores.ui, &f.app.spaces);
    let open_in = |place: Place| ui.get().open_in(&place).cloned();

    // One that is not open is left alone.
    spaces.update(|s| s.assign(&group, &second, None));
    assert_eq!(open_in(Place::Space(second.clone())), None);
    spaces.update(|s| s.assign(&group, &first, None));

    let here = Place::Space(first.clone());
    ui.update(|ui| ui.select_conversation(&group, Some(here.clone())));
    spaces.update(|s| s.assign(&group, &second, None));
    assert_eq!(*ui.get().place(), here);
    assert_eq!(open_in(here.clone()).as_ref(), Some(&group));
    assert_eq!(open_in(Place::Space(second)).as_ref(), Some(&group));
    spaces.update(|s| s.unassign(&group));
    assert_eq!(*ui.get().place(), here);
    assert_eq!(open_in(Place::Home).as_ref(), Some(&group));

    // A direct chat is in Home all along.
    ui.update(|ui| ui.select_conversation(&direct, Some(Place::Home)));
    let third = space("Third", &[]);
    spaces.update(|s| s.assign(&direct, &third, None));
    assert_eq!(open_in(Place::Space(third)), None);
}

// Between the services

/// Annika's safety number changed. Her chat is open and a message to her is on its way.
fn sending_to_annika() -> (Fixture, ConversationId) {
    let mut f = Fixture::with(Rc::default(), Duration::from_millis(100));
    f.start().unwrap();
    let chat = f.annika();
    f.app
        .stores
        .ui
        .update(|ui| ui.select_conversation(&chat, Some(Place::Home)));
    f.open(&chat);
    let sending = f.app.send.send(OutgoingDraft::text(chat.clone(), "hi"));
    f.time
        .runtime
        .spawn(async move { drop(sending.await) })
        .detach();
    f.time.settle();
    (f, chat)
}

fn asks_for_a_review(f: &Fixture) -> bool {
    let ui = f.app.stores.ui.get();
    matches!(ui.modal(), Some(Modal::SafetyNumberChange { .. }))
}

#[test]
fn a_send_stopped_by_a_new_safety_number_opens_the_review() {
    let (mut f, chat) = sending_to_annika();
    f.advance(1000);
    let ui = f.app.stores.ui.get();
    let Some(Modal::SafetyNumberChange {
        chat: about,
        contacts,
        nonce,
    }) = ui.modal()
    else {
        panic!("no review was opened");
    };
    assert!(*about == chat && contacts.len() == 1);
    let identities = f.app.stores.identities.get();
    let trust = identities.trust(&contacts[0]);
    assert_eq!(trust, Some(KnownTrust::Key(IdentityTrust::Untrusted)));
    let messages = f.app.stores.messages.get();
    let row = messages.find_by_nonce(&chat, nonce).unwrap();
    assert_eq!(row.status, MessageStatus::Failed);
}

#[test]
fn the_review_does_not_open_over_someone_who_is_busy_or_elsewhere() {
    let (mut f, _) = sending_to_annika();
    f.advance(1);
    f.app.note_input();
    f.advance(1000);
    assert!(!asks_for_a_review(&f));

    let (mut f, _) = sending_to_annika();
    let elsewhere = ConversationId::group("walks");
    f.app
        .stores
        .ui
        .update(|ui| ui.select_conversation(&elsewhere, None));
    f.advance(1000);
    assert!(!asks_for_a_review(&f));
}

#[test]
fn what_the_user_pressed_before_the_send_does_not_keep_the_review_away() {
    let mut f = Fixture::with(Rc::default(), Duration::from_millis(100));
    f.start().unwrap();
    let chat = f.annika();
    f.app
        .stores
        .ui
        .update(|ui| ui.select_conversation(&chat, Some(Place::Home)));
    f.app.note_input();
    f.wait(|app| app.send.send(OutgoingDraft::text(chat, "hi")))
        .unwrap();
    assert!(asks_for_a_review(&f));
}

#[test]
fn a_chat_deleted_on_the_phone_does_not_stay_open() {
    let mut f = Fixture::on(linked(Some("me")));
    let chat = ConversationId::group("walks");
    let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
    f.fake.conversations.always(Ok(vec![group]));
    f.start().unwrap();
    let stores = f.app.stores.clone();
    stores.ui.update(|ui| ui.select_conversation(&chat, None));
    assert_eq!(stores.ui.get().selected(), Some(&chat));
    f.fake.events.emit(&Event::RequestAnswered {
        chat: chat.clone(),
        also_known_as: None,
        answer: PhoneAnswer::Delete,
        at: NOW + 1,
    });
    f.time.settle();
    assert_eq!(stores.ui.get().selected(), None);
    assert!(stores.conversations.get().get(&chat).is_none());
    assert!(
        !f.fake
            .take_asked()
            .iter()
            .any(|call| call.starts_with("answer"))
    );
}

#[test]
fn the_chats_shown_are_saved_for_an_account_that_can_be_linked_again() {
    let key = "snowdrop.accountSnapshot:signal-cli:me";
    let started = |relinkable: bool| {
        let mut f = Fixture::on(linked(Some("me")));
        f.fake.relinkable.set(relinkable);
        f.start().unwrap();
        f.fake
            .events
            .emit(&Event::ContactUpdated(contact("ana").into()));
        f
    };
    let mut f = started(true);
    f.advance(29_000);
    assert_eq!(f.disk.get(key), None);
    f.advance(1_000);
    assert!(f.disk.get(key).unwrap().contains("ana"));
    let group = Conversation::group(ConversationId::group("walks"), "Walks", Vec::new());
    for change in [
        Event::ContactUpdated(contact("bo").into()),
        Event::ConversationUpdated(group.into()),
    ] {
        f.disk.remove(key).unwrap();
        f.fake.events.emit(&change);
        f.advance(30_000);
        assert!(f.disk.get(key).is_some(), "{change:?}");
    }

    let mut f = started(false);
    f.advance(60_000);
    assert_eq!(f.disk.get(key), None);

    let mut f = started(true);
    f.wait(|app| async move { app.clear_account_data().await })
        .unwrap();
    f.advance(60_000);
    assert_eq!(f.disk.get(key), None);
}

#[test]
fn notifications_begin_with_the_first_live_message() {
    let mut f = Fixture::new();
    let settings = &f.app.stores.settings;
    settings.update(|s| s.connection.mock_liveliness = false);
    let chat = f.annika();
    let annika = f.demo().world(|w| w.people["annika"].clone());
    let message = Message {
        conversation_id: chat,
        ..snowdrop_core::testing::message(annika.as_str(), NOW + 10_000)
    };
    f.advance(20_000);
    f.demo().emit(Event::Message {
        message: message.into(),
        server_at: None,
    });
    f.time.settle();
    assert_eq!(f.screen.0.borrow().len(), 1);
}

#[test]
fn accepting_a_request_sends_the_receipts_held_back() {
    let mut f = Fixture::on(linked(Some("me")));
    let features = [Feature::MessageRequests, Feature::ReadSync];
    f.fake.features.set(features.into_iter().collect());
    let bo = ConversationId::direct(&"bo".into());
    f.fake.contacts.always(Ok(vec![Contact {
        in_contacts: false,
        ..contact("bo")
    }]));
    let chat = Conversation {
        kind: ConversationKind::Direct,
        ..Conversation::group(bo.clone(), "", vec!["me".into(), "bo".into()])
    };
    f.fake.conversations.always(Ok(vec![chat]));
    let hello = Message {
        conversation_id: bo.clone(),
        ..snowdrop_core::testing::message("bo", NOW - 1000)
    };
    f.wait(|app| app.app().archive.run(|h| h.upsert(hello, |_, new| new)))
        .unwrap();
    f.start().unwrap();
    let (reads, read) = (f.app.sync.reads().clone(), bo.clone());
    f.wait(|_| async move { reads.mark_read(&read).await.map(drop) })
        .unwrap();
    f.fake.take_asked();
    assert!(f.wait(|app| app.requests.accept(&bo)));
    let asked = f.fake.take_asked();
    let told = |what: &str| asked.iter().position(|call| call.starts_with(what));
    let (answered, receipts) = (told("answer").unwrap(), told("read receipt"));
    assert!(receipts.is_some_and(|at| at > answered), "{asked:?}");
}

#[test]
fn removed_originals_are_gone_from_the_photos_on_screen_too() {
    let mut f = Fixture::on(linked(Some("me")));
    let chat = ConversationId::group("walks");
    let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
    f.fake.conversations.always(Ok(vec![group]));
    f.start().unwrap();
    f.open(&chat);
    let answered = Attachment {
        id: "sent1".into(),
        content_type: "image/png".into(),
        ..Attachment::default()
    };
    f.fake.send.once(Ok(SendResult {
        sent_at: NOW,
        attachments: Some(vec![answered]),
        ..SendResult::default()
    }));
    let photo = OutgoingFile {
        name: "a.png".to_owned(),
        content_type: "image/png".to_owned(),
        data: FileData::Memory(vec![7; 9].into()),
        size: Some((3, 4)),
        voice_note: false,
    };
    let draft = OutgoingDraft {
        files: vec![photo],
        ..OutgoingDraft::text(chat.clone(), "look")
    };
    f.wait(|app| app.send.send(draft)).unwrap();
    let originals = |f: &Fixture| {
        let messages = f.app.stores.messages.get();
        let window = messages.window(&chat).unwrap().messages().to_vec();
        let files = window.iter().flat_map(|m| m.attachments.clone());
        files.filter(|a| a.original).count()
    };
    let usage = |f: &mut Fixture| {
        f.wait(|app| async move { app.sent_originals_usage(None, |_| ()).await })
            .unwrap()
            .photos
    };
    assert_eq!((originals(&f), usage(&mut f)), (1, 1));
    let drop_before = |f: &mut Fixture, at| {
        f.wait(move |app| async move { app.drop_sent_originals(at, |_| ()).await })
            .unwrap()
    };
    drop_before(&mut f, Some(1));
    assert_eq!((originals(&f), usage(&mut f)), (1, 1));
    drop_before(&mut f, None);
    assert_eq!((originals(&f), usage(&mut f)), (0, 0));
}

/// What follows a connect, seen by connecting again.
#[test]
fn deletes_that_failed_are_finished_at_the_next_connect() {
    let mut f = Fixture::on(linked(Some("me")));
    f.fake
        .features
        .set([Feature::AttachmentDelete].into_iter().collect());
    let chat = ConversationId::group("walks");
    let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
    f.fake.conversations.always(Ok(vec![group]));
    f.start().unwrap();
    let count = |f: &mut Fixture| {
        let chat = chat.clone();
        f.wait(|app| app.app().archive.run(move |h| h.count(&chat)))
            .unwrap()
    };
    let store = |f: &mut Fixture, message: Message| {
        f.wait(|app| app.app().archive.run(|h| h.upsert(message, |_, new| new)))
            .unwrap();
    };
    let photo = Attachment {
        id: "photo".into(),
        content_type: "image/png".into(),
        ..Attachment::default()
    };
    let message = Message {
        conversation_id: chat.clone(),
        attachments: vec![photo],
        ..snowdrop_core::testing::message("bo", NOW - 1000)
    };
    store(&mut f, message);
    f.app.app().archive.script([Step::Fail]);
    f.fake
        .delete_attachments
        .once(Err(Error::new(ErrorKind::Unreachable, "")));
    let remove = chat.clone();
    assert!(f.wait(|app| app.requests.remove(&remove)));
    assert_eq!(count(&mut f), 1);
    f.fake.take_asked();

    let asked = |f: &Fixture| {
        let asked = f.fake.take_asked();
        asked.iter().any(|call| call == "delete attachments photo")
    };
    f.wait(|app| async move { app.relinked().await }).unwrap();
    assert_eq!(count(&mut f), 0);
    assert!(asked(&f), "the backend refuses");
    f.wait(|app| async move { app.relinked().await }).unwrap();
    assert!(asked(&f), "and is asked again");
}

#[test]
fn the_archive_is_imported_and_again_after_the_history_was_cleared() {
    let mut f = Fixture::on(linked(Some("me")));
    let features = [Feature::History, Feature::HistoryArchive];
    f.fake.features.set(features.into_iter().collect());
    f.fake.archive_id.always(Ok(Some("archive".to_owned())));
    f.start().unwrap();
    // It waits until what was missed has come in.
    f.advance(60_000);
    let record = "snowdrop.historyImport:signal-cli:me";
    assert!(f.disk.get(record).is_some());
    f.wait(|app| async move { app.clear_history().await })
        .unwrap();
    assert!(f.disk.get(record).is_none());
    f.wait(|app| async move { app.relinked().await }).unwrap();
    f.advance(60_000);
    assert!(f.disk.get(record).is_some());
}

#[test]
fn a_message_whose_time_is_up_goes_as_soon_as_it_is_come_across() {
    let mut f = Fixture::on(linked(Some("me")));
    let chat = ConversationId::group("walks");
    let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
    f.fake.conversations.always(Ok(vec![group]));
    f.start().unwrap();
    let past = Message {
        conversation_id: chat.clone(),
        expires_at: Some(NOW - 1),
        ..snowdrop_core::testing::message("bo", NOW - 1000)
    };
    f.wait(|app| app.app().archive.run(|h| h.upsert(past, |_, new| new)))
        .unwrap();
    f.open(&chat);
    f.advance(1);
    let left = f.wait(|app| app.app().archive.run(move |h| h.count(&chat)));
    assert_eq!(left.unwrap(), 0);
}

#[test]
fn a_message_on_its_way_when_the_app_was_killed_comes_back_as_failed() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("killed");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let settings = linked(Some("me")).get("snowdrop.settings").unwrap();
    let disk = Rc::new(Disk {
        history: Some(folder.join("history.db")),
        ..Disk::default()
    });
    disk.set("snowdrop.settings", &settings).unwrap();
    let chat = ConversationId::group("walks");
    let started = |disk: &Rc<Disk>| {
        let mut f = Fixture::on(Rc::clone(disk));
        let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
        f.fake.conversations.always(Ok(vec![group]));
        f.start().unwrap();
        f.open(&chat);
        f
    };
    let mut f = started(&disk);
    let never = f.fake.send.held();
    let sending = f.app.send.send(OutgoingDraft::text(chat.clone(), "slow"));
    let runtime = f.time.runtime.clone();
    runtime.spawn(async move { drop(sending.await) }).detach();
    f.time.settle();
    drop((f, never));

    let f = started(&disk);
    let messages = f.app.stores.messages.get();
    let window = messages.window(&chat).unwrap();
    let row = window.messages().last().unwrap();
    assert_eq!(
        (row.body.as_str(), row.status),
        ("slow", MessageStatus::Failed)
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn contacts_are_asked_for_again_where_that_is_possible() {
    let mut f = Fixture::on(linked(Some("me")));
    f.start().unwrap();
    f.fake.take_asked();
    f.wait(|app| async move { app.sync_contacts().await })
        .unwrap();
    assert!(!f.fake.take_asked().contains(&"sync contacts".to_owned()));
    f.fake
        .features
        .set([Feature::ContactSync].into_iter().collect());
    f.wait(|app| async move { app.sync_contacts().await })
        .unwrap();
    assert_eq!(f.fake.take_asked(), ["sync contacts"]);
}

// Quitting

#[test]
fn a_closed_app_does_no_more() {
    let mut f = Fixture::new();
    f.close();
    let settings = &f.app.stores.settings;
    settings.update(|s| s.connection.mock_liveliness = false);
    settings.update(|s| s.connection.mock_liveliness = true);
    assert!(!f.demo().is_lively());
    let local = f.disk.get(DEMO_LOCAL);
    note(&f, "bo", "too late");
    f.advance(1000);
    assert_eq!(f.disk.get(DEMO_LOCAL), local);
}

#[test]
fn quitting_waits_shortly_for_a_send_to_be_recorded() {
    let mut f = Fixture::on(linked(Some("me")));
    let chat = ConversationId::group("walks");
    let group = Conversation::group(chat.clone(), "Walks", vec!["me".into()]);
    f.fake.conversations.always(Ok(vec![group]));
    f.start().unwrap();
    f.open(&chat);
    let _never = f.fake.send.held();
    let sending = f.app.send.send(OutgoingDraft::text(chat.clone(), "slow"));
    let runtime = f.time.runtime.clone();
    runtime.spawn(async move { drop(sending.await) }).detach();
    f.time.settle();
    let before = runtime.now();
    // Nothing may be left to do once it resolves: the process ends then.
    let app = Rc::clone(&f.app);
    f.time.block_on(async move { app.stop_waiting().await });
    assert!(runtime.now() - before <= 500);
    let messages = f.app.stores.messages.get();
    let window = messages.window(&chat).unwrap();
    let row = window.messages().last().unwrap();
    assert!(row.status == MessageStatus::Failed && row.send_unconfirmed);
}

#[test]
fn linking_again_starts_over() {
    let mut f = Fixture::on(linked(Some("me")));
    f.start().unwrap();
    f.fake.take_asked();
    f.wait(|app| async move { app.relinked().await }).unwrap();
    let asked = f.fake.take_asked();
    let calls: Vec<_> = asked.iter().map(String::as_str).collect();
    assert!(calls.starts_with(&["disconnect", "connect"]), "{calls:?}");
    assert_eq!(phase(&f), Phase::Ready);
}

#[test]
fn a_closed_app_leaves_nothing_behind() {
    let mut f = Fixture::new();
    f.close();
    let app = Rc::downgrade(f.app.app());
    drop(f);
    assert_eq!(app.strong_count(), 0);
}

// Taking over from the app before

/// What the old app kept: how it was connected, a look, and things of its account.
fn brought() -> std::collections::BTreeMap<String, String> {
    let settings = r##"{"v":5,"data":{"appearance":{"accent":"#112233"},"connection":{"backend":"signal-cli","account":null,"desktop":{"mode":"external","account":"+15550100","externalUrl":"http://127.0.0.1:9000"}}}}"##;
    [
        ("snowdrop.settings", settings),
        ("snowdrop.signal-cli.cursor.sse.+15550100", "42"),
        (
            "snowdrop.local:signal-cli:+15550100",
            r#"{"v":1,"data":{"contactNotes":{"ana":"met in Lisbon"}}}"#,
        ),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into()
}

/// The app after everything was brought over, its history included, and `account` was linked.
fn linked_after_bringing_over(account: &str) -> (Fixture, usize) {
    let name = format!("snowdrop-brought-{}{account}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("messages.db");
    let _ = std::fs::remove_file(&path);
    let key = snowdrop_history::Key32::from_slice(&[7; 32]).unwrap();
    let mut history = snowdrop_history::History::open(&path, &key).unwrap();
    let message = snowdrop_core::testing::message("ana", 5);
    history.store_as_they_are(vec![message]).unwrap();
    drop(history);
    let disk = Rc::new(Disk {
        history: Some(path),
        ..Disk::default()
    });
    futures_util::FutureExt::now_or_never(keep_records(&*disk, brought()))
        .unwrap()
        .unwrap();
    // The user chose it on the welcome screen.
    let chosen = disk.get("snowdrop.settings").unwrap();
    let chosen = chosen.replacen(
        r#""data":{"#,
        r#""data":{"connection":{"backend":"signal-cli"},"#,
        1,
    );
    disk.set("snowdrop.settings", &chosen).unwrap();
    let mut f = Fixture::on(disk);
    f.found_account(account);
    let left = f.app.app().archive.run(|h| h.is_empty());
    let is_empty = f.time.block_on(left).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    (f, usize::from(!is_empty))
}

#[test]
fn settings_come_over_and_how_the_old_app_was_connected_does_not() {
    let disk = Rc::new(Disk::default());
    futures_util::FutureExt::now_or_never(keep_records(&*disk, brought()))
        .unwrap()
        .unwrap();
    let settings = load(&*disk, &SettingsSchema::default()).data;
    assert_eq!(settings.appearance.accent.as_deref(), Some("#112233"));
    // Nothing connects by itself, and nothing to what the old app uses.
    assert!(settings.connection == snowdrop_core::stores::settings::Settings::default().connection);
    let names = disk.keys();
    assert!(names.iter().all(|name| !name.contains("cursor")));
}

#[test]
fn the_account_it_was_finds_its_messages_and_notes() {
    let (f, messages) = linked_after_bringing_over("+15550100");
    assert_eq!(messages, 1);
    let local = f.app.stores.local.get();
    assert_eq!(local.note(&ContactId::from("ana")), "met in Lisbon");
}

#[test]
fn another_account_never_sees_the_messages_that_were_brought_over() {
    let (f, messages) = linked_after_bringing_over("+15550111");
    assert_eq!(messages, 0);
    let local = f.app.stores.local.get();
    assert_eq!(local.note(&ContactId::from("ana")), "");
}

#[test]
fn records_from_before_there_were_accounts_go_to_the_one_that_was_used() {
    let disk = Rc::new(Disk::default());
    let mut all = brought();
    let early = r#"{"v":1,"data":{"contactNotes":{"bo":"likes tea","ana":"an older note"}}}"#;
    all.insert("snowdrop.local".to_owned(), early.to_owned());
    futures_util::FutureExt::now_or_never(keep_records(&*disk, all))
        .unwrap()
        .unwrap();
    assert_eq!(disk.get("snowdrop.local"), None);
    let own = disk.get("snowdrop.local:signal-cli:+15550100").unwrap();
    assert!(own.contains("met in Lisbon") && own.contains("likes tea"));
    assert!(!own.contains("an older note"));
}
