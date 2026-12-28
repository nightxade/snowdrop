//! A Signal of its own: `fake-signal` of the snowdrop-daemon repository, with people who write to
//! us, and the program on the real daemon, linked to it. Nothing reaches Signal's servers.

use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};
use snowdrop_journey::{App, Node};

use crate::common::{Computer, connect, plain_picture, protect};

/// A message goes through the server, the daemon and signal-cli's format before it is on screen.
const ARRIVAL: Duration = Duration::from_secs(15);

pub const PACK: &str = "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a";

/// A program that answers each line with one.
struct Talks {
    process: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Talks {
    fn start(command: &mut Command) -> Self {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            input: process.stdin.take(),
            output: BufReader::new(process.stdout.take().unwrap()),
            process,
        }
    }

    fn hear(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("it answers")
    }

    fn ask(&mut self, question: &Value) -> Value {
        writeln!(self.input.as_mut().unwrap(), "{question}").unwrap();
        self.hear()
    }
}

impl Drop for Talks {
    /// It ends when nobody can ask any more.
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.process.wait();
    }
}

/// Where the daemon's repository is, or its programs.
fn built(variable: &str, path: &str) -> PathBuf {
    let built = env::var_os(variable).map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../../snowdrop-daemon/target")
                .join(path)
        },
        PathBuf::from,
    );
    assert!(
        built.exists(),
        "there is no {}: see native/daemon.sh",
        built.display()
    );
    built
}

pub struct World {
    pub computer: Computer,
    signal: RefCell<Talks>,
    /// What the program takes for signal-cli: the daemon, told where its Signal is.
    daemon: PathBuf,
    /// What the daemon keeps of us.
    pub account: PathBuf,
    people: Cell<u32>,
    groups: Cell<u32>,
    accepted: RefCell<Vec<String>>,
}

impl World {
    /// With an account that is linked already.
    pub fn new() -> Self {
        let world = Self::unlinked();
        world.signal(&json!({ "cmd": "account", "n": 1 }));
        world
    }

    pub fn unlinked() -> Self {
        let mut computer = Computer::new();
        let account = computer.display.folder().join("account");
        fs::create_dir(&account).unwrap();
        let program = built("SNOWDROP_FAKE_SIGNAL_BIN", "debug/fake-signal");
        let mut signal = Talks::start(Command::new(program).arg("--config").arg(&account));
        let hello = signal.hear();
        let says = |what: &str| hello[what].as_str().unwrap().to_owned();
        let daemon = computer.display.folder().join("daemon");
        let script = format!(
            "#!/bin/bash
echo $$ >'{0}.pid'
while [ -e '{0}.held' ]; do sleep 0.05; done
exec '{1}' --test-server '{2}' --test-ca '{3}' --test-trust-root '{4}' \"$@\" > >(tee -a '{0}.said')
",
            daemon.display(),
            built(
                "SNOWDROP_DAEMON_BIN",
                "scenario-daemon/debug/snowdrop-daemon"
            )
            .display(),
            says("address"),
            says("ca"),
            says("trust_root"),
        );
        fs::write(&daemon, script).unwrap();
        fs::set_permissions(&daemon, fs::Permissions::from_mode(0o700)).unwrap();
        // To link an account it is found like any signal-cli. One it has linked runs on nothing else,
        // and it is looked for in this place alone.
        computer.use_signal_cli(&daemon);
        let place = computer.kept().join("bin/snowdrop-daemon");
        fs::create_dir_all(&place).unwrap();
        symlink(&daemon, place.join("snowdrop-daemon")).unwrap();
        computer.set("SNOWDROP_NATIVE_SIGNAL_CLI_DATA", &account);
        Self {
            computer,
            signal: RefCell::new(signal),
            daemon,
            account,
            people: Cell::default(),
            groups: Cell::default(),
            accepted: RefCell::default(),
        }
    }

    /// Has something happen there, and gives what comes of it.
    #[track_caller]
    pub fn signal(&self, what: &Value) -> Value {
        let answer = self.signal.borrow_mut().ask(what);
        assert_eq!(answer["ok"], true, "{what}: {}", answer["error"]);
        answer
    }

    /// Starts the program for the first time, and connects it.
    pub fn open(&self) -> App<'_> {
        let mut app = self.begin();
        connect(&mut app);
        app.wait_for(".sd-sidebar");
        app.wait_until(".sd-connection-banner", <[Node]>::is_empty);
        app
    }

    /// The same up to the choice of what to connect to.
    pub fn begin(&self) -> App<'_> {
        self.accept();
        let mut app = self.computer.start(&[]);
        protect(&mut app);
        app
    }

    /// As if we had answered these people long ago. Only a daemon can note it.
    fn accept(&self) {
        let accepted = self.accepted.take();
        if accepted.is_empty() {
            return;
        }
        let mut command = Command::new(&self.daemon);
        command.arg("--config").arg(&self.account);
        let mut daemon = Talks::start(command.args(["jsonRpc", "--receive-mode=manual"]));
        for person in accepted {
            let question = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "sendMessageRequestResponse",
                "params": { "recipient": [person], "type": "accept" },
            });
            let answer = daemon.ask(&question);
            assert!(answer.get("result").is_some(), "{answer}");
        }
    }

    /// Has the server close the daemon's connection, and waits for the next one.
    pub fn drop_connection(&self) {
        let made = || self.signal(&json!({ "cmd": "state" }))["connections"].as_u64();
        let before = made();
        self.signal(&json!({ "cmd": "drop_connections" }));
        until("the daemon to connect again", || {
            (made() > before).then_some(())
        });
    }

    /// Kills the daemon. The program starts it again at once, but it waits for
    /// [`World::start_daemon`].
    pub fn stop_daemon(&self) {
        fs::write(self.beside("held"), "").unwrap();
        let id = fs::read_to_string(self.beside("pid")).unwrap();
        let killed = Command::new("kill").args(["-KILL", id.trim()]).status();
        assert!(killed.unwrap().success());
    }

    pub fn start_daemon(&self) {
        fs::remove_file(self.beside("held")).unwrap();
    }

    fn beside(&self, what: &str) -> PathBuf {
        self.daemon.with_extension(what)
    }

    /// Someone we know. They have no name until they publish one, and their chat then has their
    /// number as its title.
    pub fn contact(&self) -> Contact<'_> {
        let contact = self.stranger();
        self.accepted.borrow_mut().push(contact.id.clone());
        contact
    }

    /// Someone who can write to us, and whom we never answered.
    pub fn stranger(&self) -> Contact<'_> {
        let n = self.people.get() + 1;
        self.people.set(n);
        let made = json!({ "cmd": "contact", "n": n, "befriend": true, "sealed": true });
        let made = self.signal(&made);
        Contact {
            world: self,
            n,
            id: made["aci"].as_str().unwrap().to_owned(),
            number: made["number"].as_str().unwrap().to_owned(),
            received: RefCell::default(),
        }
    }

    /// A group that `creator` made, with us and `members`. We learn of it when someone writes.
    pub fn group(&self, title: &str, creator: &Contact, members: &[&Contact]) -> Group<'_> {
        let n = self.groups.get() + 1;
        self.groups.set(n);
        let members: Vec<_> = members.iter().map(|member| member.n).collect();
        self.signal(&json!({
            "cmd": "group", "n": n, "creator": creator.n, "title": title, "members": members,
        }));
        Group { world: self, n }
    }

    /// Our own profile, as a linked account has one. For all that takes its key: making a group and
    /// changing the profile. After the contacts are made, and before the program starts.
    pub fn has_profile(&self) {
        self.signal(&json!({ "cmd": "our_profile", "given_name": "Old" }));
    }

    /// Takes the files we send.
    pub fn takes_files(&self) {
        self.signal(&json!({ "cmd": "accept_uploads" }));
    }

    /// A pack with one sticker, which a contact can send and we can have installed.
    pub fn sticker_pack(&self, installed: bool) {
        let sticker = json!({ "id": 0, "emoji": "😀", "data": picture() });
        self.signal(&json!({
            "cmd": "sticker_pack", "title": "Journey pack", "stickers": [sticker],
            "installed": installed, "pack_id": PACK, "pack_key": "bc".repeat(32),
        }));
    }

    /// Our phone scans the code on the screen: it holds the last link the daemon gave.
    pub fn approve_link(&self) {
        let said = fs::read_to_string(self.beside("said")).unwrap();
        let start = said.rfind("sgnl://").expect("the daemon gave a link");
        let link = said[start..].split('"').next().unwrap();
        self.signal(&json!({ "cmd": "approve_link", "uri": link }));
    }

    /// The device our account belongs to, which is told what we do on this one.
    pub fn phone(&self) -> Phone<'_> {
        self.phone_with(false)
    }

    /// One with old messages to hand over, or without.
    pub fn phone_with(&self, history: bool) -> Phone<'_> {
        self.signal(&json!({ "cmd": "phone", "history": history }));
        Phone {
            world: self,
            told: RefCell::default(),
        }
    }
}

fn wait<T>(is_so: impl Fn() -> Option<T>) -> Option<T> {
    let end = Instant::now() + ARRIVAL;
    loop {
        let found = is_so();
        if found.is_some() || Instant::now() > end {
            return found;
        }
        sleep(Duration::from_millis(20));
    }
}

/// Waits until this is so at the other end.
#[track_caller]
pub fn until<T>(what: &str, is_so: impl Fn() -> Option<T>) -> T {
    wait(is_so).unwrap_or_else(|| panic!("waited for {what}"))
}

pub struct Contact<'a> {
    world: &'a World,
    pub n: u32,
    pub id: String,
    pub number: String,
    received: RefCell<Vec<Value>>,
}

impl Contact<'_> {
    /// Has them do this, with these details. The time it was sent is what others name it by.
    #[track_caller]
    pub fn does(&self, what: &str, details: Value) -> u64 {
        let mut asked = details;
        asked["cmd"] = what.into();
        asked["contact"] = self.n.into();
        self.world.signal(&asked)["timestamp"]
            .as_u64()
            .unwrap_or_default()
    }

    #[track_caller]
    pub fn says(&self, text: &str) -> u64 {
        self.does("says", json!({ "text": text }))
    }

    /// Everything they were sent so far that has this in it.
    pub fn sent(&self, what: &str) -> Vec<Value> {
        let news = self
            .world
            .signal(&json!({ "cmd": "inbox", "contact": self.n }));
        let mut received = self.received.borrow_mut();
        received.extend(news["messages"].as_array().cloned().unwrap_or_default());
        let with = received.iter().filter(|one| one.get(what).is_some());
        with.cloned().collect()
    }

    /// Waits until they were sent something with `what` in it that is like this.
    #[track_caller]
    pub fn gets(&self, what: &str, is_it: impl Fn(&Value) -> bool) -> Value {
        let found = || self.sent(what).into_iter().find(|one| is_it(one));
        wait(found).unwrap_or_else(|| panic!("no such {what}, but {:?}", self.sent(what)))
    }

    #[track_caller]
    pub fn gets_text(&self, text: &str) -> Value {
        self.gets("text", |one| one["text"] == text)
    }

    /// How often they were sent this.
    pub fn count(&self, text: &str) -> usize {
        let sent = self.sent("text");
        sent.iter().filter(|one| one["text"] == text).count()
    }
}

pub struct Group<'a> {
    world: &'a World,
    n: u32,
}

impl Group<'_> {
    pub fn says(&self, who: &Contact, text: &str) {
        self.world.signal(&json!({
            "cmd": "group_says", "group": self.n, "contact": who.n, "text": text,
        }));
    }

    /// Has `who` change it.
    pub fn edit(&self, who: &Contact, edit: &str, details: Value) {
        let mut asked = details;
        asked["cmd"] = "group_edit".into();
        asked["group"] = self.n.into();
        asked["contact"] = who.n.into();
        asked["edit"] = edit.into();
        self.world.signal(&asked);
    }
}

pub struct Phone<'a> {
    world: &'a World,
    told: RefCell<Vec<Value>>,
}

impl Phone<'_> {
    /// Sends its list of contacts.
    pub fn syncs_contacts(&self, contacts: &Value) {
        self.world
            .signal(&json!({ "cmd": "phone_contacts", "contacts": contacts }));
    }

    /// Sends the settings it shares with us, all switched on.
    pub fn syncs_settings(&self) {
        self.world.signal(&json!({
            "cmd": "phone_configuration", "read_receipts": true, "typing_indicators": true,
            "link_previews": true,
        }));
    }

    /// All it was told so far that is of this kind. Some kinds are no more than their name.
    pub fn told(&self, kind: &str) -> Vec<Value> {
        let news = self
            .world
            .signal(&json!({ "cmd": "inbox", "who": "phone" }));
        let news = news["messages"].as_array().cloned().unwrap_or_default();
        let kinds = news
            .into_iter()
            .filter_map(|one| one["sync_kinds"].as_array().cloned());
        let mut told = self.told.borrow_mut();
        told.extend(kinds.flatten());
        let of_kind = |one: &&Value| one["kind"] == kind || **one == *kind;
        told.iter().filter(of_kind).cloned().collect()
    }

    #[track_caller]
    pub fn is_told(&self, kind: &str, is_it: impl Fn(&Value) -> bool) -> Value {
        let found = || self.told(kind).into_iter().find(|one| is_it(one));
        wait(found).unwrap_or_else(|| panic!("no such {kind}, but {:?}", self.told(kind)))
    }
}

/// A picture as PNG, in base64.
pub fn picture() -> String {
    BASE64_STANDARD.encode(plain_picture())
}
