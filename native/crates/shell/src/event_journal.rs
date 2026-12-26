//! The events the UI has not stored yet, in a file: signal-cli has told the server it has them, so after a crash or a
//! quit this is the only copy.
//!
//! It lies in signal-cli's `data` folder, which is in RAM, survives a crash of the app, and is sealed into the vault
//! by each sync and on quit (docs/agents/ENCRYPTION.md). Never use it on a folder that is on a disk. Losing the file
//! or a write costs only this protection, so failures are logged and nothing else.
//!
//! One line per event or acknowledgement, after a first line that keeps the vault's sync from taking the file for a
//! JSON document.

use crate::events::HeldEvent;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The file, in signal-cli's `data` folder.
pub const JOURNAL: &str = ".snowdrop-unstored";
const HEADER: &str = "snowdrop unstored events 1\n";
/// How much the file may grow past what is held before it is written afresh.
const SLACK: u64 = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    Event {
        seq: u64,
        account: String,
        kind: String,
        data: Value,
    },
    Stored {
        upto: u64,
        account: String,
    },
}

/// The same, borrowed, for writing.
#[derive(Serialize)]
struct EventLine<'a> {
    seq: u64,
    account: &'a str,
    kind: &'a str,
    data: &'a Value,
}

/// An event left by an earlier run.
pub struct Unstored {
    pub account: String,
    pub kind: String,
    pub data: Value,
}

#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    /// Written whole here, then renamed: outside `data`, so a sync never sees it.
    tmp: PathBuf,
    size: u64,
    /// The size after the last time it was written whole.
    base: u64,
    /// A write failed part way: what is in the file is not to be appended to.
    broken: bool,
}

/// signal-cli's messages. The other kinds say something about this run only, and snowdrop-daemon (`ack`) keeps its
/// own until told.
fn is_kept(event: &HeldEvent) -> bool {
    event.ack.is_none() && matches!(event.kind.as_str(), "receive" | "attachmentBackfill")
}

fn encode(seq: u64, event: &HeldEvent) -> std::io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(&EventLine {
        seq,
        account: &event.account,
        kind: &event.kind,
        data: &event.data,
    })?;
    line.push(b'\n');
    Ok(line)
}

impl Journal {
    /// Opens the file in `dir` (signal-cli's `--config` folder) and hands back what an earlier run left in it. Call
    /// [`rewrite`](Self::rewrite) before anything else: the numbers in the file are the earlier run's.
    pub fn open(dir: &Path) -> std::io::Result<(Self, Vec<Unstored>)> {
        let data = dir.join("data");
        std::fs::create_dir_all(&data)?;
        crate::config::secure_dir(&data).map_err(|e| std::io::Error::other(e.message))?;
        let path = data.join(JOURNAL);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut left: Vec<(u64, Unstored)> = Vec::new();
        let mut unreadable = 0;
        for line in bytes
            .split(|b| *b == b'\n')
            .skip(1)
            .filter(|l| !l.is_empty())
        {
            match serde_json::from_slice(line) {
                Ok(Line::Event {
                    seq,
                    account,
                    kind,
                    data,
                }) => left.push((
                    seq,
                    Unstored {
                        account,
                        kind,
                        data,
                    },
                )),
                Ok(Line::Stored { upto, account }) => {
                    left.retain(|(seq, e)| *seq > upto || e.account != account);
                }
                Err(_) => unreadable += 1,
            }
        }
        if unreadable > 0 {
            log::warn!("{unreadable} line(s) of the unstored events couldn't be read");
        }
        let journal = Self {
            path,
            tmp: dir.join(format!("{JOURNAL}.tmp")),
            size: 0,
            base: 0,
            broken: true,
        };
        Ok((journal, left.into_iter().map(|(_, e)| e).collect()))
    }

    pub fn push(&mut self, seq: u64, event: &HeldEvent, held: &VecDeque<(u64, HeldEvent)>) {
        if is_kept(event) {
            self.add(encode(seq, event), held);
        }
    }

    /// Everything of `account` up to `upto` is stored; `held` is what is left.
    pub fn stored(&mut self, upto: u64, account: &str, held: &VecDeque<(u64, HeldEvent)>) {
        if self.size == 0 && !self.broken {
            return;
        }
        if self.size > self.base + SLACK || !held.iter().any(|(_, e)| is_kept(e)) {
            return self.rewrite(held);
        }
        let line = serde_json::to_vec(&Line::Stored {
            upto,
            account: account.to_owned(),
        });
        self.add(
            line.map(|mut l| {
                l.push(b'\n');
                l
            })
            .map_err(Into::into),
            held,
        );
    }

    fn add(&mut self, line: std::io::Result<Vec<u8>>, held: &VecDeque<(u64, HeldEvent)>) {
        if self.broken {
            return self.rewrite(held);
        }
        let appended = line.and_then(|line| {
            let bytes = if self.size == 0 {
                [HEADER.as_bytes(), &line].concat()
            } else {
                line
            };
            // By path each time: linking again puts another `data` folder in place. Never made here: after the
            // vault has wiped the folder a late message must not bring it back.
            options().append(true).open(&self.path)?.write_all(&bytes)?;
            Ok(bytes.len() as u64)
        });
        match appended {
            Ok(n) => self.size += n,
            Err(e) => {
                self.broken = true;
                log::warn!("couldn't keep an event for after a crash: {e}");
            }
        }
    }

    /// Writes the file afresh with exactly what is held; empty when nothing is.
    pub fn rewrite(&mut self, held: &VecDeque<(u64, HeldEvent)>) {
        let written = (|| {
            let mut bytes = Vec::new();
            for (seq, event) in held.iter().filter(|(_, e)| is_kept(e)) {
                if bytes.is_empty() {
                    bytes.extend_from_slice(HEADER.as_bytes());
                }
                bytes.extend(encode(*seq, event)?);
            }
            options()
                .write(true)
                .truncate(true)
                .open(&self.tmp)?
                .write_all(&bytes)?;
            std::fs::rename(&self.tmp, &self.path)?;
            Ok::<_, std::io::Error>(bytes.len() as u64)
        })();
        self.broken = written.is_err();
        match written {
            Ok(n) => (self.size, self.base) = (n, n),
            Err(e) => {
                let _ = std::fs::remove_file(&self.tmp);
                log::warn!("couldn't write the unstored events: {e}");
            }
        }
    }
}

fn options() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
