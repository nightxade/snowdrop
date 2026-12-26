//! The work that waits for a connection.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt;
use snowdrop_core::services::post_connect::{PostConnect, Stage};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{Error, ErrorKind};

#[derive(Default, Clone)]
struct Ran(Rc<RefCell<Vec<&'static str>>>);

impl Ran {
    fn step(&self, steps: &PostConnect, stage: Stage, name: &'static str) {
        let ran = self.clone();
        steps.add(stage, name, move || {
            ran.0.borrow_mut().push(name);
            async { Ok(()) }.boxed_local()
        });
    }

    fn take(&self) -> Vec<&'static str> {
        self.0.take()
    }
}

fn run(time: &mut TestRuntime, steps: &PostConnect, stage: Stage) {
    let work = steps.run(stage);
    time.block_on(work);
}

#[test]
fn steps_of_a_stage_run_once_in_the_order_added() {
    let mut time = TestRuntime::starting_at(0);
    let (steps, ran) = (PostConnect::default(), Ran::default());
    ran.step(&steps, Stage::AfterReady, "c");
    ran.step(&steps, Stage::BeforeLive, "a");
    ran.step(&steps, Stage::BeforeLive, "b");
    run(&mut time, &steps, Stage::BeforeLive);
    assert_eq!(ran.take(), ["a", "b"]);
    run(&mut time, &steps, Stage::AfterReady);
    run(&mut time, &steps, Stage::BeforeLive);
    assert_eq!(ran.take(), ["c"]);
}

#[test]
fn a_failed_step_does_not_stop_the_others_and_runs_again() {
    let mut time = TestRuntime::starting_at(0);
    let (steps, ran) = (PostConnect::default(), Ran::default());
    let failures = Rc::new(RefCell::new(1));
    let left = Rc::clone(&failures);
    let seen = ran.clone();
    steps.add(Stage::AfterReady, "flaky", move || {
        seen.0.borrow_mut().push("flaky");
        let fail = std::mem::take(&mut *left.borrow_mut()) == 1;
        async move {
            if fail {
                Err(Error::new(ErrorKind::Io, ""))
            } else {
                Ok(())
            }
        }
        .boxed_local()
    });
    ran.step(&steps, Stage::AfterReady, "next");
    run(&mut time, &steps, Stage::AfterReady);
    assert_eq!(ran.take(), ["flaky", "next"]);
    run(&mut time, &steps, Stage::AfterReady);
    assert_eq!(ran.take(), ["flaky"]);
}

#[test]
fn a_reset_makes_every_step_due_again() {
    let mut time = TestRuntime::starting_at(0);
    let (steps, ran) = (PostConnect::default(), Ran::default());
    ran.step(&steps, Stage::AfterReady, "a");
    run(&mut time, &steps, Stage::AfterReady);
    steps.reset();
    run(&mut time, &steps, Stage::AfterReady);
    assert_eq!(ran.take(), ["a", "a"]);
}

#[test]
fn a_reset_stops_a_run_after_the_step_it_is_in() {
    let mut time = TestRuntime::starting_at(0);
    let (steps, ran) = (PostConnect::default(), Ran::default());
    let (release, held) = futures_channel::oneshot::channel::<()>();
    let held = RefCell::new(Some(held));
    steps.add(Stage::AfterReady, "slow", move || {
        let held = held.take();
        async move {
            if let Some(held) = held {
                let _ = held.await;
            }
            Ok(())
        }
        .boxed_local()
    });
    ran.step(&steps, Stage::AfterReady, "after");
    let work = steps.run(Stage::AfterReady);
    time.runtime.spawn(work).detach();
    time.settle();
    steps.reset();
    release.send(()).ok();
    time.settle();
    assert!(ran.take().is_empty());
    // What the stopped run had done is not recorded.
    run(&mut time, &steps, Stage::AfterReady);
    assert_eq!(ran.take(), ["after"]);
}
