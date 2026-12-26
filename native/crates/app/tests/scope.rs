//! Whose data a record holds.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use snowdrop_app::scope::{Scope, Scoped, hand_over};
use snowdrop_core::records::{MemoryRecords, Records, load, save};
use snowdrop_core::stores::local::{Local, LocalSchema};

const ME: &str = "0a1b2c3d-1111-2222-3333-444455556666";
const OTHER: &str = "99999999-1111-2222-3333-444455556666";

fn account(id: &str) -> Scope {
    Scope::new("signal-cli", Some(id))
}

fn pending() -> Scope {
    Scope::new("signal-cli", None)
}

fn noted(notes: &[(&str, &str)]) -> Local {
    let mut local = Local::default();
    for (who, note) in notes {
        local.set_note(&(*who).into(), note);
    }
    local
}

#[test]
fn the_demo_has_one_scope_and_every_account_its_own() {
    assert_eq!(Scope::new("mock", None).to_string(), "demo");
    assert_eq!(Scope::new("mock", Some("anything")), Scope::Demo);
    assert_eq!(pending().to_string(), "signal-cli:pending");
    assert_eq!(Scope::new("signal-cli", Some("")), pending());
    assert_eq!(
        account("+15550001").key("snowdrop.local"),
        "snowdrop.local:signal-cli:+15550001"
    );
    assert!(pending().is_pending() && !account(ME).is_pending() && !Scope::Demo.is_pending());
}

#[test]
fn a_scope_in_the_log_does_not_name_the_account() {
    assert!(!format!("{:?}", account(ME)).contains(ME));
}

#[test]
fn signing_out_clears_what_is_the_accounts_and_nothing_else() {
    let own = [
        format!("snowdrop.local:signal-cli:{ME}"),
        format!("snowdrop.local:signal-cli:{ME}.backup"),
        "snowdrop.local:signal-cli:pending".to_owned(),
        format!("snowdrop.historyImport:signal-cli:{ME}"),
        format!("snowdrop.sentMarkers:signal-cli:{ME}"),
        format!("snowdrop.deleted:signal-cli:{ME}"),
        format!("snowdrop.deleted:signal-cli:{ME}.backup"),
        format!("snowdrop.accountSnapshot:signal-cli:{ME}"),
        format!("snowdrop.signal-cli.peers.{ME}"),
        format!("snowdrop.signal-cli.left-groups.{ME}"),
        format!("snowdrop.signal-cli.cursor.tauri.{ME}"),
        format!("snowdrop.signal-cli.cursor.sse.{ME}"),
    ];
    let kept = [
        format!("snowdrop.spaces:signal-cli:{ME}"),
        "snowdrop.spaces:signal-cli:pending".to_owned(),
        "snowdrop.settings".to_owned(),
        "snowdrop.local:demo".to_owned(),
        format!("snowdrop.local:signal-cli:{OTHER}"),
        format!("snowdrop.deleted:signal-cli:{OTHER}"),
        format!("snowdrop.signal-cli.peers.{OTHER}"),
        format!("snowdrop.signal-cli.cursor.tauri.{OTHER}"),
        "snowdrop.pendingHistoryClear".to_owned(),
    ];
    let all: Vec<_> = own.iter().chain(&kept).cloned().collect();
    assert_eq!(account(ME).records_to_clear(&all), own);
    let placeholder = ["snowdrop.local:signal-cli:pending"];
    assert_eq!(pending().records_to_clear(&all), placeholder);
    assert_eq!(Scope::Demo.records_to_clear(&all), ["snowdrop.local:demo"]);
}

/// What `next` has after `held` was in memory under `previous`.
fn handed(records: &dyn Records, previous: &Scope, next: &Scope, held: Local) -> Local {
    hand_over(records, LocalSchema, (previous, next), held, Local::merge)
}

#[test]
fn what_was_written_before_the_account_was_known_becomes_its_own() {
    let records = MemoryRecords::default();
    let held = noted(&[("bo", "before")]);
    let first = handed(&records, &pending(), &account(ME), held.clone());
    assert!(first == held);

    // An account that has data already keeps it where both have something.
    let stored = noted(&[("ana", "known already"), ("bo", "stored")]);
    save(&records, &Scoped::new(LocalSchema, &account(ME)), &stored).unwrap();
    let held = noted(&[("bo", "before"), ("cy", "new")]);
    let folded = handed(&records, &pending(), &account(ME), held);
    let note = |who: &str| folded.note(&who.into()).to_owned();
    assert_eq!(
        [note("ana"), note("bo"), note("cy")],
        ["known already", "stored", "new"]
    );
}

#[test]
fn nothing_of_one_account_goes_to_another() {
    let records = MemoryRecords::default();
    let held = noted(&[("bo", "first account")]);
    let fresh = handed(&records, &account(OTHER), &account(ME), held.clone());
    assert!(fresh == Local::default());

    let scoped = Scoped::new(LocalSchema, &account(ME));
    let stored = noted(&[("cy", "second account")]);
    save(&records, &scoped, &stored).unwrap();
    assert!(handed(&records, &account(OTHER), &account(ME), held) == stored);
    assert!(load(&records, &scoped).data == stored);
}
