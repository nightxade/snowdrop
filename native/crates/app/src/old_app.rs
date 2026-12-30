//! The records brought over from the app this one takes over from: they have the same names and
//! the same text.

use std::collections::BTreeMap;

use snowdrop_core::archive::Archive;
use snowdrop_core::error::Result;
use snowdrop_core::records::{Json, Records, Schema, load, save};
use snowdrop_core::stores::local::{Local, LocalSchema};
use snowdrop_core::stores::settings::SettingsSchema;
use snowdrop_core::stores::spaces::{SpacesData, SpacesSchema};
use snowdrop_history::History;
use snowdrop_signal_cli::storage_keys::{BROUGHT_OVER_KEY, CURSOR_KEY_PREFIX};

use crate::connections::Connection;
use crate::scope::{Scope, Scoped};
use crate::settings_schema;

/// What signal-cli's connection is called.
const SIGNAL_CLI: &str = "signal-cli";

/// Whether the user has not chosen what to connect to: there are no chats of this app then.
pub fn is_unused(records: &dyn Records, connections: &[Box<dyn Connection>]) -> bool {
    let settings = load(records, &settings_schema(connections)).data;
    settings.connection.backend.is_none()
}

/// Settings without how the app was connected, and the account they were for.
fn without_connection(raw: &str) -> Option<(String, Option<String>)> {
    let mut record = Json::parse(raw)?;
    let Json::Object(fields) = &mut record else {
        return None;
    };
    let Some(Json::Object(data)) = fields.get_mut("data") else {
        return None;
    };
    let was = data.shift_remove("connection").unwrap_or_default();
    let account = |of: &Json| {
        let account = of.get("account").and_then(Json::as_str);
        account.filter(|a| !a.is_empty()).map(str::to_owned)
    };
    let account = account(&was).or_else(|| was.get("desktop").and_then(account));
    Some((record.to_string(), account))
}

/// Gives a record from before there was one for each account to the account it was for. The old
/// app does the same when it starts, but it may not have since.
fn file<S: Schema + Clone>(
    records: &dyn Records,
    schema: &S,
    scope: &Scope,
    merge: impl Fn(&S::Data, &S::Data) -> S::Data,
) -> Result<()> {
    let Some(raw) = records.get(schema.key()) else {
        return Ok(());
    };
    // Only the demo puts something there of itself.
    let is_seeded = Json::parse(&raw).is_some_and(|record| {
        record.get("data").and_then(|d| d.get("seeded")) == Some(&Json::Bool(true))
    });
    let scope = if is_seeded { &Scope::Demo } else { scope };
    let target = Scoped::new(schema.clone(), scope);
    let early = load(records, schema).data;
    let data = if records.get(target.key()).is_none() {
        early
    } else {
        merge(&load(records, &target).data, &early)
    };
    save(records, &target, &data)?;
    records.remove(schema.key())
}

/// Keeps the records of the old app as this one's.
///
/// How it was connected stays behind: this app has to be linked by itself, since only one program
/// may use a linked account. What signal-cli had delivered to the old app says nothing about this
/// one's either.
pub async fn keep_records(records: &dyn Records, brought: BTreeMap<String, String>) -> Result<()> {
    let settings = SettingsSchema::default();
    let mut account = None;
    for (name, value) in brought {
        if name.starts_with(CURSOR_KEY_PREFIX) {
            continue;
        }
        if name != settings.key() {
            records.set(&name, &value)?;
        } else if let Some((value, of)) = without_connection(&value) {
            records.set(&name, &value)?;
            account = of;
        }
    }
    if let Some(account) = &account {
        records.set(BROUGHT_OVER_KEY, account)?;
    }
    let scope = Scope::new(SIGNAL_CLI, account.as_deref());
    file(records, &SpacesSchema, &scope, SpacesData::merge)?;
    file(records, &LocalSchema, &scope, Local::merge)?;
    records.stored().await
}

/// The app is connected to `account` now. Messages that were brought over from another one are
/// removed before any of them is shown. The old app still has them.
pub(crate) fn connected_to(account: &str, records: &dyn Records, archive: Option<&Archive>) {
    let Some(of) = records.get(BROUGHT_OVER_KEY) else {
        return;
    };
    if of != account
        && let Some(archive) = archive
    {
        log::info!("the messages that were brought over are of another account: removing them");
        // It is done before anything that is asked of the history from now on.
        drop(archive.run(History::clear_messages));
    }
    if let Err(error) = records.remove(BROUGHT_OVER_KEY) {
        log::warn!("a note about what was brought over is left: {error}");
    }
}
