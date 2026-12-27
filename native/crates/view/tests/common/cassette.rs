//! A microphone that hears what a test says.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, ready};
use snowdrop_view::compose::{Hears, Microphone, NotRecorded, Recorded, Tape};

type Hear = Rc<dyn Fn(Hears)>;

#[derive(Default)]
pub struct Cassette {
    /// Why it can't record, from now on.
    pub fails: RefCell<Option<NotRecorded>>,
    /// While there is one, the microphone is on.
    on: Rc<RefCell<Option<Hear>>>,
    length: Rc<RefCell<Duration>>,
}

struct Turning {
    on: Rc<RefCell<Option<Hear>>>,
    length: Rc<RefCell<Duration>>,
}

impl Drop for Turning {
    fn drop(&mut self) {
        self.on.take();
    }
}

impl Tape for Turning {
    fn finish(self: Box<Self>) -> LocalBoxFuture<'static, Result<Recorded, NotRecorded>> {
        Box::pin(ready(Ok(Recorded {
            mp3: b"what was said"[..].into(),
            levels: vec![10, 200],
            length: *self.length.borrow(),
        })))
    }
}

impl Microphone for Cassette {
    fn record(
        &self,
        hear: Box<dyn Fn(Hears)>,
    ) -> LocalBoxFuture<'static, Result<Box<dyn Tape>, NotRecorded>> {
        if let Some(why) = *self.fails.borrow() {
            return Box::pin(ready(Err(why)));
        }
        self.on.replace(Some(hear.into()));
        self.length.replace(Duration::ZERO);
        let tape = Turning {
            on: Rc::clone(&self.on),
            length: Rc::clone(&self.length),
        };
        // Built here, so that it is dropped with whoever waits for it.
        Box::pin(async move { Ok(Box::new(tape) as Box<dyn Tape>) })
    }
}

#[allow(dead_code, reason = "not every test records")]
impl Cassette {
    pub fn is_on(&self) -> bool {
        self.on.borrow().is_some()
    }

    pub fn hears(&self, what: Hears) {
        if let Hears::Level(_, length) = what {
            self.length.replace(length);
        }
        let hear = self.on.borrow().clone();
        hear.expect("it is on")(what);
    }

    /// Someone speaks until the recording is this long.
    pub fn speaks(&self, seconds: u64) {
        self.hears(Hears::Level(120, Duration::from_secs(seconds)));
    }
}
