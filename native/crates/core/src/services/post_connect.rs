//! What must happen after the backend connects: the one owner of the steps the app wires up, so
//! that no way of connecting (the first, a retry, a reconnect) can skip one.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;

use crate::error::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Once the first sync is done, before the first live event is let through, so that no
    /// listener can miss one.
    BeforeLive,
    /// Once the session is ready.
    AfterReady,
}

struct Step {
    stage: Stage,
    name: &'static str,
    run: Box<dyn Fn() -> LocalBoxFuture<'static, Result<()>>>,
}

#[derive(Default)]
struct Inner {
    steps: RefCell<Vec<Rc<Step>>>,
    /// The steps that have succeeded, by position. A reset puts a new set here, which is how a
    /// run from before it knows to stop.
    done: RefCell<Rc<RefCell<BTreeSet<usize>>>>,
}

#[derive(Clone, Default)]
pub struct PostConnect(Rc<Inner>);

impl fmt::Debug for PostConnect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostConnect").finish_non_exhaustive()
    }
}

impl PostConnect {
    /// Registers a step; the steps of a stage run in the order added.
    pub fn add(
        &self,
        stage: Stage,
        name: &'static str,
        run: impl Fn() -> LocalBoxFuture<'static, Result<()>> + 'static,
    ) {
        self.0.steps.borrow_mut().push(Rc::new(Step {
            stage,
            name,
            run: Box::new(run),
        }));
    }

    /// The connection ended: every step is due again, and a run still going stops after the step
    /// it is on.
    pub fn reset(&self) {
        self.0.done.take();
    }

    /// Runs the stage's steps that have not succeeded. One that fails is logged, stays due and
    /// stops none of the others.
    pub fn run(&self, stage: Stage) -> impl Future<Output = ()> + use<> {
        let inner = Rc::clone(&self.0);
        async move {
            let done = Rc::clone(&inner.done.borrow());
            let current = || Rc::ptr_eq(&done, &inner.done.borrow());
            let mut at = 0;
            while current() {
                let Some(step) = inner.steps.borrow().get(at).cloned() else {
                    break;
                };
                if step.stage == stage && !done.borrow().contains(&at) {
                    let result = (step.run)().await;
                    match result {
                        Ok(()) if current() => {
                            done.borrow_mut().insert(at);
                        }
                        Err(error) if current() => {
                            log::error!(
                                "post-connect step \"{}\" failed: {:?}",
                                step.name,
                                error.kind
                            );
                        }
                        _ => {}
                    }
                }
                at += 1;
            }
        }
    }
}
