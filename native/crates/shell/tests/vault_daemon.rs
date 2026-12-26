//! snowdrop-daemon's store through the signal-cli vault (docs/agents/ENCRYPTION.md, "signal-cli vault"): the
//! account lives in `data/daemon/<name>.db` in WAL mode, and everything committed has to come back after an exit, a
//! killed app with the RAM folder intact, and one whose RAM folder is gone. Synthetic data only.

// Carried over from the Tauri shell: a failed step should end the test, and style lints are left alone.
#![allow(clippy::unwrap_used, clippy::pedantic)]

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use snowdrop_shell::aead::Key32;
use snowdrop_shell::vault::{
    InstanceLock, SessionHandle, StartKind, VAULT_ID_LEN, Vault, VaultSession,
};

const REGISTRY: &str = r#"{"version":1,"accounts":[{"path":"0a1b","importedFrom":"123456"}]}"#;
const STORE: &str = "data/daemon/0a1b.db";

struct World {
    dir: tempfile::TempDir,
    key: [u8; 32],
}

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
            key: [7; 32],
        }
    }

    fn runtime(&self) -> PathBuf {
        self.dir.path().join("runtime")
    }

    fn start(&self) -> (SessionHandle, StartKind) {
        let vault = Vault::open(
            &self.dir.path().join("vault"),
            Key32::from_slice(&self.key).expect("32 bytes"),
            [1; VAULT_ID_LEN],
        )
        .expect("vault");
        let lock = InstanceLock::acquire(&self.dir.path().join("app")).expect("lock");
        let session = VaultSession::start(vault, self.runtime(), lock).expect("session");
        let kind = session.last_start();
        (session.into_handle(), kind)
    }
}

fn write(root: &Path, relpath: &str, contents: &str) {
    let path = root.join(relpath);
    fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    fs::write(path, contents).expect("write");
}

/// A store as the daemon keeps one open: WAL, and nothing checkpointed, so the rows are only in the `-wal` file.
fn open_store(runtime: &Path) -> Connection {
    let path = runtime.join(STORE);
    fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    let db = Connection::open(&path).expect("open");
    db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .expect("wal");
    db.execute_batch(
        "PRAGMA wal_autocheckpoint = 0; CREATE TABLE IF NOT EXISTS message(body TEXT)",
    )
    .expect("schema");
    db
}

fn add(db: &Connection, body: &str) {
    db.execute("INSERT INTO message VALUES (?1)", [body])
        .expect("insert");
}

fn bodies(runtime: &Path) -> Vec<String> {
    let db = Connection::open(runtime.join(STORE)).expect("open");
    let mut statement = db
        .prepare("SELECT body FROM message ORDER BY rowid")
        .expect("prepare");
    let rows = statement.query_map([], |r| r.get(0)).expect("query");
    rows.collect::<Result<_, _>>().expect("rows")
}

fn populate(runtime: &Path) -> Connection {
    write(
        runtime,
        "data/accounts.json",
        r#"{"accounts":[],"version":2}"#,
    );
    write(runtime, "data/daemon/accounts.json", REGISTRY);
    write(
        runtime,
        "data/signal-cli-before-daemon/accounts.json",
        "before",
    );
    let db = open_store(runtime);
    add(&db, "first");
    add(&db, "second");
    assert!(
        runtime
            .join(format!("{STORE}-wal"))
            .metadata()
            .expect("wal")
            .len()
            > 0
    );
    db
}

fn assert_all_there(runtime: &Path) {
    assert_eq!(
        fs::read_to_string(runtime.join("data/daemon/accounts.json")).expect("registry"),
        REGISTRY
    );
    assert_eq!(
        fs::read_to_string(runtime.join("data/signal-cli-before-daemon/accounts.json"))
            .expect("backup"),
        "before"
    );
    assert_eq!(bodies(runtime), ["first", "second"]);
}

#[test]
fn the_daemons_store_comes_back_after_an_exit_with_its_wal_rows() {
    let world = World::new();
    let (session, _) = world.start();
    let db = populate(&world.runtime());
    // The exit: the daemon is stopped first, but a killed one leaves its WAL, so keep it.
    session.finish().expect("final sync");
    // The handle holds the instance lock.
    drop(session);
    drop(db);
    assert!(!world.runtime().exists(), "the RAM folder is wiped");

    let (_session, kind) = world.start();
    assert_eq!(kind, StartKind::Fresh);
    assert_all_there(&world.runtime());
}

#[test]
fn after_a_kill_with_the_ram_folder_intact_nothing_is_lost() {
    let world = World::new();
    let (session, _) = world.start();
    let db = populate(&world.runtime());
    // A killed app: no sync, the WAL still on disk.
    std::mem::forget(db);
    drop(session);

    let (session, kind) = world.start();
    assert_eq!(kind, StartKind::Recovered);
    assert_all_there(&world.runtime());
    // And what was recovered is in the vault: it survives the folder going too.
    session.finish().expect("final sync");
    drop(session);
    let (_session, _) = world.start();
    assert_all_there(&world.runtime());
}

#[test]
fn after_a_kill_with_the_ram_folder_gone_the_last_sync_is_there() {
    let world = World::new();
    let (session, _) = world.start();
    let db = populate(&world.runtime());
    session.sync().expect("sync");
    add(&db, "after the last sync");
    std::mem::forget(db);
    drop(session);
    fs::remove_dir_all(world.runtime()).expect("power cut");

    let (_session, kind) = world.start();
    assert_eq!(kind, StartKind::Fresh);
    assert_all_there(&world.runtime());
}
