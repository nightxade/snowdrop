//! The two keys, and what every record is sealed and looked up with.

use serde::Serialize;
use serde::de::DeserializeOwned;
use snowdrop_crypto::{Key32, blind, hkdf_subkey, open, seal};
use zeroize::Zeroizing;

use crate::HistoryError;

/// A stand-in for a name, as stored.
pub(crate) type Blind = [u8; 32];

#[derive(Debug)]
pub(crate) struct Keys {
    blind: Key32,
    seal: Key32,
}

impl Keys {
    pub(crate) fn new(master: &Key32) -> Self {
        Self {
            blind: hkdf_subkey(master, "snowdrop/history/blind/v1"),
            seal: hkdf_subkey(master, "snowdrop/history/seal/v1"),
        }
    }

    /// `kind` keeps equal names of different sorts apart.
    pub(crate) fn blind(&self, kind: &str, name: &str) -> Blind {
        let input = Zeroizing::new([kind.as_bytes(), b"\0", name.as_bytes()].concat());
        blind(&self.blind, &input)
    }

    /// `place` is what pins the record where it is: its table and readable keys.
    pub(crate) fn seal(&self, table: &str, place: &[&Blind], plain: &[u8]) -> Vec<u8> {
        seal(&self.seal, plain, &aad(table, place))
    }

    /// `None` when it cannot be read here: tampered with, moved, or sealed under another key.
    pub(crate) fn open(
        &self,
        table: &str,
        place: &[&Blind],
        sealed: &[u8],
    ) -> Option<Zeroizing<Vec<u8>>> {
        open(&self.seal, sealed, &aad(table, place)).ok()
    }

    pub(crate) fn seal_json<T: Serialize>(
        &self,
        table: &str,
        place: &[&Blind],
        value: &T,
    ) -> Result<Vec<u8>, HistoryError> {
        let plain = Zeroizing::new(serde_json::to_vec(value).map_err(|_| HistoryError::Encode)?);
        Ok(self.seal(table, place, &plain))
    }

    pub(crate) fn open_json<T: DeserializeOwned>(
        &self,
        table: &str,
        place: &[&Blind],
        sealed: &[u8],
    ) -> Option<T> {
        serde_json::from_slice(&self.open(table, place, sealed)?).ok()
    }
}

fn aad(table: &str, place: &[&Blind]) -> Vec<u8> {
    let mut out = [table.as_bytes(), b"\0"].concat();
    for part in place {
        out.extend_from_slice(*part);
    }
    out
}
