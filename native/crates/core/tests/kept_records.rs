//! Records in an encrypted database.

use std::cell::RefCell;
use std::rc::Rc;

use snowdrop_core::archive::{Archive, Step};
use snowdrop_core::records::{KeptRecords, Records};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind};
use snowdrop_history::History;

fn open(time: &mut TestRuntime, archive: &Archive) -> KeptRecords {
    let (runtime, archive) = (time.runtime.clone(), archive.clone());
    let read = async move { KeptRecords::read(&runtime, archive).await };
    time.block_on(read).expect("they can be read")
}

fn archive() -> Archive {
    Archive::here(History::in_memory().expect("it opens"))
}

#[test]
fn they_are_there_again_at_the_next_start() {
    let mut time = TestRuntime::starting_at(0);
    let archive = archive();
    let records = open(&mut time, &archive);
    records.set("settings", "dark").expect("taken");
    records.set("settings", "light").expect("taken");
    records.set("drafts", "hello").expect("taken");
    records.remove("drafts").expect("taken");
    assert_eq!(records.get("settings").as_deref(), Some("light"));
    time.block_on(records.stored()).expect("stored");
    drop(records);

    let again = open(&mut time, &archive);
    assert_eq!(again.keys(), ["settings"]);
    assert_eq!(again.get("settings").as_deref(), Some("light"));
}

#[test]
fn what_was_asked_for_is_written_though_they_are_let_go_of() {
    let mut time = TestRuntime::starting_at(0);
    let archive = archive();
    let records = open(&mut time, &archive);
    records.set("settings", "dark").expect("taken");
    drop(records);
    time.settle();
    let again = open(&mut time, &archive);
    assert_eq!(again.get("settings").as_deref(), Some("dark"));
}

#[test]
fn a_refused_write_is_told_and_counts_until_the_record_is_written_after_all() {
    let mut time = TestRuntime::starting_at(0);
    let archive = archive();
    let records = open(&mut time, &archive);
    let told = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&told);
    let failures = records.failures().expect("there can be some");
    let _listening = failures.subscribe(move |error: &Error| heard.borrow_mut().push(error.kind));

    archive.script([Step::Fail]);
    records.set("settings", "dark").expect("taken");
    records.set("drafts", "hello").expect("taken");
    let stored = time.block_on(records.stored());
    assert_eq!(stored.expect_err("one is not").kind, ErrorKind::Io);
    assert_eq!(*told.borrow(), [ErrorKind::Io]);
    // The app goes on with what it was given.
    assert_eq!(records.get("settings").as_deref(), Some("dark"));

    records.set("settings", "dark").expect("taken");
    time.block_on(records.stored()).expect("now they all are");
}
