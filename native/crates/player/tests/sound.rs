//! Sounds from memory, played in time and heard by nobody.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glib::MainContext;
use snowdrop_player::{Heard, Output, Phase, Player, Status, listen};

const SECOND: u32 = 8000;

/// So many seconds of silence.
fn silence(seconds: u32) -> Arc<[u8]> {
    let size = seconds * SECOND * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((size + 36).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(SECOND.to_le_bytes());
    wav.extend((SECOND * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(size.to_le_bytes());
    wav.resize(wav.len() + size as usize, 0);
    wav.into()
}

struct Here {
    context: MainContext,
    player: Player,
    changes: Rc<Cell<usize>>,
}

impl Here {
    fn until(&self, what: &str, is_so: impl Fn(&Player) -> bool) {
        let start = Instant::now();
        while !is_so(&self.player) {
            let waited = start.elapsed();
            assert!(
                waited < Duration::from_secs(10),
                "{what}: {:?}",
                self.player
            );
            self.context.iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn until_ready(&self) {
        self.until("ready", |player| player.status().phase == Phase::Ready);
    }
}

fn with(bytes: Arc<[u8]>, test: impl FnOnce(&Here)) {
    let context = MainContext::new();
    let run = || {
        let changes = Rc::<Cell<usize>>::default();
        let count = Rc::clone(&changes);
        let hear = move || count.set(count.get() + 1);
        let player = Player::sound(bytes, Output::Nowhere, hear).unwrap();
        test(&Here {
            context: context.clone(),
            player,
            changes,
        });
    };
    context.with_thread_default(run).unwrap();
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn it_waits_to_be_played_and_ends() {
    with(silence(1), |here| {
        assert_eq!(here.player.status(), Status::default());
        here.until_ready();
        assert_eq!(here.player.duration(), Some(ms(1000)));
        assert_eq!(here.player.position(), Duration::ZERO);
        assert!(!here.player.status().playing);
        let start = Instant::now();
        here.player.play();
        here.until("ended", |player| player.status().ended);
        assert!(!here.player.status().playing);
        // In time, not as fast as it can.
        assert!(start.elapsed() > ms(900), "{:?}", start.elapsed());
        // Ready, and the end.
        assert_eq!(here.changes.get(), 2);
        // Once more, from the start.
        here.player.play();
        assert!(!here.player.status().ended);
        here.until("ends again", |player| player.status().ended);
    });
}

#[test]
fn what_it_is_told_while_it_opens_it_does_then() {
    with(silence(60), |here| {
        here.player.play();
        here.player.seek(ms(30_000));
        assert!(here.player.status().playing);
        assert_eq!(here.player.position(), ms(30_000));
        here.until("plays from there", |player| {
            player.status().phase == Phase::Ready
                && player.position() > ms(30_000)
                && player.position() < ms(33_000)
        });
        here.player.pause();
        assert!(!here.player.status().playing);
    });
}

#[test]
fn of_many_places_the_last_one_counts() {
    // As large as a file can get that Signal takes.
    with(silence(6000), |here| {
        here.until_ready();
        for minute in 1..=90 {
            here.player.seek(Duration::from_secs(minute * 60));
        }
        let last = Duration::from_secs(90 * 60);
        assert_eq!(here.player.position(), last);
        here.player.play();
        here.until("goes on from there", |player| {
            player.position() > last && player.position() < last + ms(60_000)
        });
        here.player.seek(ms(10));
        here.player.pause();
        here.until("back at the start", |player| player.position() < ms(500));
    });
}

#[test]
fn an_end_it_was_sent_away_from_is_not_its_end() {
    with(silence(4), |here| {
        here.until_ready();
        for _ in 0..20 {
            here.player.seek(ms(4000));
            here.player.seek(ms(1000));
            here.player.play();
            // It gets there, and goes on.
            here.until("goes on", |player| {
                assert!(!player.status().ended);
                player.position() > ms(1000)
            });
            here.player.pause();
        }
    });
}

#[test]
fn it_plays_faster() {
    with(silence(60), |here| {
        here.player.set_speed(2.0);
        here.until_ready();
        here.player.play();
        here.until("began", |player| player.position() > ms(100));
        let (from, start) = (here.player.position(), Instant::now());
        here.until("went on", |player| player.position() > from + ms(1000));
        // By the clock it plays to, however late this is looked at.
        let (took, went) = (start.elapsed(), here.player.position() - from);
        assert!(went > took * 3 / 2, "{went:?} in {took:?}");
    });
}

#[test]
fn what_is_no_sound_fails() {
    for bytes in [&b"not a sound at all, by any means"[..], b""] {
        with(bytes.into(), |here| {
            here.player.play();
            here.until("failed", |player| player.status().phase == Phase::Failed);
            assert!(!here.player.status().playing);
            here.player.play();
            assert!(!here.player.status().playing);
        });
    }
}

/// A second of a loud tone after one of silence.
fn half_loud() -> Arc<[u8]> {
    let mut wav = silence(2).to_vec();
    let loud = wav.len() - (SECOND * 2) as usize;
    for (at, sample) in wav[loud..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let high = if at % 20 < 10 { i16::MAX } else { -i16::MAX };
        *sample = high.to_le_bytes();
    }
    wav.into()
}

fn heard(bytes: Arc<[u8]>, longest: Duration) -> (Heard, Vec<f32>) {
    let samples = Arc::<Mutex<Vec<f32>>>::default();
    let into = Arc::clone(&samples);
    let listening = listen(bytes, longest, move |new| {
        into.lock().unwrap().extend(new);
    });
    let heard = MainContext::new().block_on(listening).unwrap();
    let samples = samples.lock().unwrap().clone();
    (heard, samples)
}

#[test]
fn a_minute_is_heard_sooner_than_it_would_be_played() {
    let start = Instant::now();
    let (whole, _) = heard(silence(60), ms(60_000));
    assert!(whole.whole);
    assert!(start.elapsed() < ms(30_000), "{:?}", start.elapsed());
}

#[test]
fn every_sample_is_heard() {
    let (whole, samples) = heard(half_loud(), ms(60_000));
    assert!(whole.whole);
    assert_eq!(whole.length, Some(ms(2000)));
    assert_eq!(samples.len(), SECOND as usize * 2);
    let (silent, loud) = samples.split_at(SECOND as usize);
    assert!(silent.iter().all(|sample| sample.abs() < 0.01));
    assert!(loud.iter().all(|sample| sample.abs() > 0.99));
}

#[test]
fn what_is_too_long_is_not_listened_to() {
    let (long, samples) = heard(silence(61), ms(60_000));
    assert_eq!(long.length, Some(ms(61_000)));
    assert!(!long.whole && samples.is_empty());
}

#[test]
fn there_is_nothing_to_hear_in_what_is_no_sound() {
    for bytes in [&b"not a sound at all, by any means"[..], b""] {
        let (nothing, samples) = heard(bytes.into(), ms(60_000));
        assert_eq!(nothing, Heard::default());
        assert!(samples.is_empty());
    }
}
