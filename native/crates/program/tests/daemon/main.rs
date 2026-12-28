//! The program with the real snowdrop-daemon, which talks to a pretend Signal: what people send us
//! and what they get from us, both ends checked. `native/daemon.sh` runs these, as they need the
//! daemon's repository.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

#[path = "../common/mod.rs"]
mod common;
mod steps;
mod world;

mod account;
mod connection;
mod contacts;
mod failures;
mod groups;
mod media;
mod messages;
mod people;
mod receiving;
mod sending;
