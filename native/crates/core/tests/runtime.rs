//! Timers and tasks in virtual time.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::testing::TestRuntime;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn timers_run_in_order_at_their_own_time_and_not_once_dropped() {
    let mut test = TestRuntime::starting_at(100);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let note = |name: &'static str| {
        let (seen, runtime) = (Rc::clone(&seen), test.runtime.clone());
        move || seen.borrow_mut().push((name, runtime.now()))
    };
    let _late = test.runtime.after(2 * SECOND, note("late"));
    let _early = test.runtime.after(SECOND, note("early"));
    let _same = test.runtime.after(SECOND, note("same"));
    drop(test.runtime.after(SECOND, note("dropped")));
    test.advance(SECOND);
    assert_eq!(*seen.borrow(), [("early", 1_100), ("same", 1_100)]);
    test.advance(5 * SECOND);
    assert_eq!(seen.borrow().last(), Some(&("late", 2_100)));
    assert_eq!(test.runtime.now(), 6_100);
}

#[test]
fn a_dropped_task_stops_and_a_detached_one_does_not() {
    let mut test = TestRuntime::starting_at(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let work = |name: &'static str| {
        let (seen, runtime) = (Rc::clone(&seen), test.runtime.clone());
        async move {
            runtime.sleep(SECOND).await;
            seen.borrow_mut().push(name);
        }
    };
    let dropped = test.runtime.spawn(work("dropped"));
    test.runtime.spawn(work("detached")).detach();
    test.settle();
    drop(dropped);
    test.advance(SECOND);
    assert_eq!(*seen.borrow(), ["detached"]);
}

#[test]
fn a_timeout_gives_up_on_slow_work_only() {
    let mut test = TestRuntime::starting_at(0);
    let runtime = test.runtime.clone();
    let results = test.block_on(async move {
        let slow = runtime.timeout(SECOND, runtime.sleep(3 * SECOND)).await;
        let quick = runtime.timeout(3 * SECOND, runtime.sleep(SECOND)).await;
        (slow, quick, runtime.now())
    });
    assert_eq!(results, (None, Some(()), 2_000));
}
