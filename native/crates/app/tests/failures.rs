//! The words for each failure, held against those of the TypeScript.

#![allow(
    clippy::unwrap_used,
    reason = "a recording that cannot be read is a failure"
)]

use serde::Deserialize;
use snowdrop_app::failures::{of_call, of_connection, of_sending};
use snowdrop_core::error::{Error, ErrorKind, Outcome, Source};

#[derive(Deserialize)]
struct Row {
    input: Input,
    output: Told,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    kind: ErrorKind,
    detail: String,
    from_signal_cli: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Told {
    connection: String,
    call: String,
    sending: [String; 4],
}

#[test]
fn every_failure_is_told_in_the_same_words() {
    let rows: Vec<Row> = serde_json::from_str(include_str!("golden/failures.json")).unwrap();
    assert!(rows.len() > 700);
    for Row { input, output } in rows {
        let mut error = Error::new(input.kind, input.detail.clone());
        error.from = input.from_signal_cli.then_some(Source::SignalCli);
        let sending = |outcome| of_sending(&error.clone().outcome(outcome), "Fallback");
        let told = Told {
            connection: of_connection(&error),
            call: of_call(&error, "Fallback"),
            sending: [
                of_sending(&error, "Fallback"),
                sending(Outcome::NotSent),
                sending(Outcome::MaybeSent),
                sending(Outcome::Unknown),
            ],
        };
        assert_eq!(told, output, "{input:?}");
    }
}
