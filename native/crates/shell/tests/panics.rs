//! What the log says when the program fails. It has a process of its own: the hook is for all of it.

use std::panic::catch_unwind;

use snowdrop_shell::applog;

#[test]
fn a_panic_is_in_the_log_with_its_place_and_without_its_words() {
    let folder = std::env::temp_dir().join(format!("snowdrop-panics-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder for the test");
    applog::install(folder.join("snowdrop.log"));
    applog::log_panics();
    let text = "what someone wrote to the user";
    assert!(catch_unwind(|| panic!("no such place in {text}")).is_err());
    let log = applog::recent(4096);
    std::fs::remove_dir_all(&folder).expect("it was there");
    assert!(log.contains("ERROR") && log.contains("panics.rs:"), "{log}");
    assert!(!log.contains(text), "{log}");
}
