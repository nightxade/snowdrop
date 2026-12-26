//! Whose data a record holds. Spaces and local state are kept apart for the demo and for each
//! account, so that nothing of one ever shows up in another. Settings are the same for all.

use std::collections::BTreeSet;
use std::fmt;

use snowdrop_core::records::{self, Json, Records, Schema, backup_key};
use snowdrop_core::services::account_snapshot::SNAPSHOT_KEY_PREFIX;
use snowdrop_core::services::deleted_messages::DELETED_MESSAGES_KEY_PREFIX;
use snowdrop_core::services::history_import::HISTORY_IMPORT_KEY_PREFIX;
use snowdrop_core::services::sent_markers::SENT_MARKERS_KEY_PREFIX;
use snowdrop_core::stores::local::LocalSchema;
use snowdrop_signal_cli::storage_keys::{
    CURSOR_KEY_PREFIX, left_groups_storage_key, peers_storage_key,
};

const DEMO_KIND: &str = "mock";

#[derive(Clone, PartialEq, Eq)]
pub enum Scope {
    /// There is one demo, and it is never a real account.
    Demo,
    /// The account is not known yet: it is told once connected. Never the connection alone, so
    /// that this cannot be mixed up with an account's data later.
    Pending {
        kind: String,
    },
    Account {
        kind: String,
        account: String,
    },
}

/// Without the account: it is personal.
impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Demo => "Demo",
            Self::Pending { .. } => "Pending",
            Self::Account { .. } => "Account",
        })
    }
}

/// The end of the names of its records.
impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Demo => f.write_str("demo"),
            Self::Pending { kind } => write!(f, "{kind}:pending"),
            Self::Account { kind, account } => write!(f, "{kind}:{account}"),
        }
    }
}

impl Scope {
    pub fn new(kind: &str, account: Option<&str>) -> Self {
        let kind = kind.to_owned();
        match account.filter(|account| !account.is_empty()) {
            _ if kind == DEMO_KIND => Self::Demo,
            Some(account) => Self::Account {
                kind,
                account: account.to_owned(),
            },
            None => Self::Pending { kind },
        }
    }

    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    pub fn key(&self, base: &str) -> String {
        format!("{base}:{self}")
    }

    /// The names of the records that go when this account signs out: everything about it but its
    /// spaces, which signing out promises to keep, as it does the settings. What was written
    /// before the account was known goes too.
    pub fn records_to_clear(&self, stored: &[String]) -> Vec<String> {
        let mut scopes = vec![self.clone()];
        let mut own = BTreeSet::new();
        if let Self::Account { kind, account } = self {
            scopes.push(Self::Pending { kind: kind.clone() });
            own.extend([peers_storage_key(account), left_groups_storage_key(account)]);
            let ending = format!(".{account}");
            let cursors = stored
                .iter()
                .filter(|key| key.starts_with(CURSOR_KEY_PREFIX) && key.ends_with(&ending));
            own.extend(cursors.cloned());
        }
        for scope in scopes {
            for base in [
                LocalSchema.key(),
                HISTORY_IMPORT_KEY_PREFIX,
                SENT_MARKERS_KEY_PREFIX,
                DELETED_MESSAGES_KEY_PREFIX,
                SNAPSHOT_KEY_PREFIX,
            ] {
                let key = scope.key(base);
                own.insert(backup_key(&key));
                own.insert(key);
            }
        }
        let there = stored.iter().filter(|key| own.contains(*key));
        there.cloned().collect()
    }
}

/// A record of one scope.
#[derive(Clone, Debug)]
pub struct Scoped<S> {
    schema: S,
    key: String,
}

impl<S: Schema> Scoped<S> {
    pub fn new(schema: S, scope: &Scope) -> Self {
        let key = scope.key(schema.key());
        Self { schema, key }
    }
}

impl<S: Schema> Schema for Scoped<S> {
    type Data = S::Data;

    fn key(&self) -> &str {
        &self.key
    }

    fn version(&self) -> u32 {
        self.schema.version()
    }

    fn defaults(&self) -> S::Data {
        self.schema.defaults()
    }

    fn migrate(&self, to: u32, data: Json) -> Json {
        self.schema.migrate(to, data)
    }

    fn parse(&self, data: Json) -> Option<S::Data> {
        self.schema.parse(data)
    }

    fn write(&self, data: &S::Data) -> Json {
        self.schema.write(data)
    }
}

/// The data of `next`, when it takes over from `previous` with `held` in memory. What was written
/// before the account was known is folded into the account's own data, which wins a conflict.
/// Nothing of one account ever goes to another.
pub fn hand_over<S: Schema>(
    records: &dyn Records,
    schema: S,
    (previous, next): (&Scope, &Scope),
    held: S::Data,
    merge: impl Fn(&S::Data, &S::Data) -> S::Data,
) -> S::Data {
    let incoming = if previous.is_pending() {
        held
    } else {
        schema.defaults()
    };
    let target = Scoped::new(schema, next);
    if records.get(target.key()).is_none() {
        return incoming;
    }
    merge(&records::load(records, &target).data, &incoming)
}
