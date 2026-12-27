//! Recordings of a tone that is made here: no test listens to a microphone.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glib::MainContext;
use snowdrop_player::{Input, RECORDED_RATE, Recording, listen};

/// Records until there are `samples`, and gives the MP3 with how many there were.
fn record(samples: usize) -> (Vec<u8>, usize) {
    let heard = Arc::new(AtomicUsize::new(0));
    let broke = Arc::new(AtomicBool::new(false));
    let (count, breaks) = (Arc::clone(&heard), Arc::clone(&broke));
    let start = Recording::start(
        Input::Tone,
        move |samples| {
            assert!(samples.iter().all(|sample| sample.abs() <= 0.31));
            count.fetch_add(samples.len(), Ordering::Relaxed);
        },
        move || breaks.store(true, Ordering::Relaxed),
    );
    let context = MainContext::new();
    let recording = context.block_on(start).unwrap();
    let begun = Instant::now();
    while heard.load(Ordering::Relaxed) < samples {
        assert!(begun.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    let mp3 = context.block_on(recording.finish()).unwrap();
    assert!(!broke.load(Ordering::Relaxed));
    (mp3, heard.load(Ordering::Relaxed))
}

#[test]
fn what_is_recorded_is_an_mp3_of_that_length() {
    let (mp3, samples) = record(RECORDED_RATE as usize);
    let seconds = f64::from(u32::try_from(samples).unwrap()) / f64::from(RECORDED_RATE);
    // 96 kbit/s, and not much more around it.
    let size = f64::from(u32::try_from(mp3.len()).unwrap());
    assert!((size / 12_000.0 - seconds).abs() < 0.15, "{size} {seconds}");

    let loudest = Arc::new(Mutex::new(0.0_f32));
    let into = Arc::clone(&loudest);
    let hear = move |samples: &[f32]| {
        let mut loudest = into.lock().unwrap();
        *loudest = samples
            .iter()
            .fold(*loudest, |most, now| most.max(now.abs()));
    };
    let listened = listen(mp3.into(), Duration::from_secs(60), hear);
    let heard = MainContext::new().block_on(listened).unwrap();
    assert!(heard.whole);
    let length = heard.length.unwrap().as_secs_f64();
    assert!((length - seconds).abs() < 0.15, "{length} {seconds}");
    let loudest = *loudest.lock().unwrap();
    assert!((loudest - 0.3).abs() < 0.05, "{loudest}");
}

#[test]
fn a_recording_that_is_dropped_stops() {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    let start = Recording::start(
        Input::Tone,
        move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        },
        || {},
    );
    let recording = MainContext::new().block_on(start).unwrap();
    drop(recording);
    let until_then = heard.load(Ordering::Relaxed);
    assert!(until_then > 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(heard.load(Ordering::Relaxed), until_then);
}
