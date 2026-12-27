//! Lets voice notes be heard.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_player::{Heard, Output, Phase, Player, listen, ready};
use snowdrop_view::{Levels, Sound, SoundState, Sounds, Wave};

/// A longer note has flat bars: it would take too long to listen to.
const LONGEST: Duration = Duration::from_secs(15 * 60);

pub struct Speaker(pub Output);

struct Playing(Player);

impl Sounds for Speaker {
    fn open(
        &self,
        bytes: Arc<[u8]>,
        changed: Box<dyn Fn()>,
    ) -> LocalBoxFuture<'static, Option<Box<dyn Sound>>> {
        let output = self.0;
        Box::pin(async move {
            let opened = match ready().await {
                Ok(()) => Player::sound(bytes, output, changed),
                Err(error) => Err(error),
            };
            match opened {
                Ok(player) => Some(Box::new(Playing(player)) as Box<dyn Sound>),
                Err(error) => {
                    log::error!("{error}");
                    None
                }
            }
        })
    }

    fn wave(&self, bytes: Arc<[u8]>) -> LocalBoxFuture<'static, Wave> {
        Box::pin(async move {
            let levels = Arc::<Mutex<Levels>>::default();
            let into = Arc::clone(&levels);
            let hear = move |samples: &[f32]| {
                into.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(samples);
            };
            let heard = listen(bytes, LONGEST, hear).await.unwrap_or_else(|error| {
                log::error!("{error}");
                Heard::default()
            });
            let levels = levels.lock().unwrap_or_else(PoisonError::into_inner);
            Wave {
                levels: if heard.whole {
                    levels.finish()
                } else {
                    Vec::new()
                },
                length: heard.length,
            }
        })
    }
}

impl Sound for Playing {
    fn state(&self) -> SoundState {
        let status = self.0.status();
        match status.phase {
            Phase::Opening => SoundState::Opening,
            Phase::Failed => SoundState::Failed,
            Phase::Ready if status.ended => SoundState::Ended,
            Phase::Ready => SoundState::Ready,
        }
    }

    fn play(&self) {
        self.0.play();
    }

    fn pause(&self) {
        self.0.pause();
    }

    fn seek(&self, to: Duration) {
        self.0.seek(to);
    }

    fn set_speed(&self, speed: f64) {
        self.0.set_speed(speed);
    }

    fn position(&self) -> Duration {
        self.0.position()
    }

    fn length(&self) -> Option<Duration> {
        self.0.duration()
    }
}
