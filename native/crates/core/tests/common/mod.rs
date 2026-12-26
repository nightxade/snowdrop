//! Replays what the TypeScript answered (`native/oracle`).

use std::fmt::Debug;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;

#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

/// Asks `answer` every question in the golden file and compares.
pub fn replay<I, O>(name: &str, answer: impl Fn(&I) -> O)
where
    I: DeserializeOwned + Debug,
    O: DeserializeOwned + Debug + PartialEq,
{
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let json = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let cases: Vec<Case<I, O>> =
        serde_json::from_str(&json).expect("a golden file in the expected shape");
    assert!(!cases.is_empty(), "{name} has no cases");
    for (at, case) in cases.iter().enumerate() {
        assert_eq!(
            answer(&case.input),
            case.output,
            "{name}, case {at}: {:?}",
            case.input
        );
    }
}
