//! Replays what the TypeScript answered (`native/oracle/theme.golden.ts`).

#![allow(dead_code, reason = "each test file uses its own part")]

use std::fmt::Debug;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Debug, Deserialize)]
pub struct Case<I, O> {
    pub input: I,
    pub output: O,
}

pub fn cases<I: DeserializeOwned, O: DeserializeOwned>(name: &str) -> Vec<Case<I, O>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let json = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let cases: Vec<Case<I, O>> = serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("{name}: not in the expected shape: {e}"));
    assert!(!cases.is_empty(), "{name} has no cases");
    cases
}

/// Asks `answer` every question in the golden file and compares.
pub fn replay<I, O>(name: &str, answer: impl Fn(&I) -> O)
where
    I: DeserializeOwned + Debug,
    O: DeserializeOwned + Debug + PartialEq,
{
    for (at, case) in cases::<I, O>(name).iter().enumerate() {
        assert_eq!(
            answer(&case.input),
            case.output,
            "{name}, case {at}: {:?}",
            case.input
        );
    }
}
