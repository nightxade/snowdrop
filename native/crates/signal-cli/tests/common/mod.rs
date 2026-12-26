//! Replays what the TypeScript answered (`native/oracle/signal-cli.golden.ts`).

#![allow(dead_code, reason = "each test file uses its own part")]

use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Deserialize)]
pub struct Case<I> {
    pub input: I,
    pub output: Value,
}

pub fn cases<I: DeserializeOwned>(name: &str) -> Vec<Case<I>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let json = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let cases: Vec<Case<I>> = serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("{name}: not in the expected shape: {e}"));
    assert!(!cases.is_empty(), "{name} has no cases");
    cases
}

/// Numbers compared as JavaScript has them: 5 and 5.0 are one number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// Asks `answer` every question in the golden file and compares. `raw` shows a failing case.
pub fn replay(name: &str, answer: impl Fn(&Value) -> Value) {
    let mut wrong = Vec::new();
    let all = cases::<Value>(name);
    for (at, case) in all.iter().enumerate() {
        let got = answer(&case.input);
        if !same(&got, &case.output) {
            wrong.push(format!(
                "case {at}: {}\n  typescript: {}\n  rust:       {got}",
                case.input, case.output
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{name}: {} of {} differ\n{}",
        wrong.len(),
        all.len(),
        wrong[..wrong.len().min(4)].join("\n")
    );
}

pub fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// An object without the keys that hold nothing.
pub fn object<const N: usize>(entries: [(&str, Option<Value>); N]) -> Value {
    Value::Object(
        entries
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key.to_owned(), value)))
            .collect(),
    )
}
