//! Whether the app is at something on another thread that goes on without anyone: reading a file,
//! decoding a picture, the database. Waiting for time, for the user or for another program is not
//! that. The journeys look at the window only when there is none.

use std::cell::Cell;
use std::marker::PhantomData;

thread_local! {
    static WORKING: Cell<usize> = const { Cell::new(0) };
}

/// Some work, from when it begins until its answer is there. For the thread the window is on.
#[derive(Debug)]
pub struct Working(PhantomData<*const ()>);

impl Working {
    pub fn begin() -> Self {
        WORKING.set(WORKING.get() + 1);
        Self(PhantomData)
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING.set(WORKING.get() - 1);
    }
}

pub fn is_working() -> bool {
    WORKING.get() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works_until_all_work_is_done() {
        assert!(!is_working());
        let (one, other) = (Working::begin(), Working::begin());
        drop(one);
        assert!(is_working());
        drop(other);
        assert!(!is_working());
    }
}
