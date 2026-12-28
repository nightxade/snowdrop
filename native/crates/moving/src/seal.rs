//! How the web app sealed its values: `webCryptoCipher.ts` and `hydratedKeyValue.ts`.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::Deserialize;
use snowdrop_crypto::{Key32, blind, hkdf_subkey};
use zeroize::Zeroizing;

const VERSION: u8 = 1;
const NONCE_LEN: usize = 12;
/// A value sealed under its readable name, and one sealed together with its name.
const SEALED_ALONE: &str = "sd1:";
const SEALED: &str = "sd2:";
const BLINDED_NAME: &str = "sk1.";
/// What the page draws itself with before the storage is open. The native app does without.
const BOOT: &str = "snowdrop.appearance.boot";

pub struct Seal {
    records: LessSafeKey,
    names: Key32,
}

impl fmt::Debug for Seal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Seal").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Named {
    k: String,
    v: String,
}

impl Seal {
    pub fn new(key: &Key32) -> Self {
        let records = hkdf_subkey(key, "snowdrop/webcache/aes-gcm/v1");
        let records = UnboundKey::new(&AES_256_GCM, records.as_bytes());
        Self {
            records: LessSafeKey::new(records.expect("the key has 32 bytes")),
            names: hkdf_subkey(key, "snowdrop/webcache/hmac/v1"),
        }
    }

    /// The name something is stored under.
    pub fn blind(&self, name: &str) -> String {
        URL_SAFE_NO_PAD.encode(blind(&self.names, name.as_bytes()))
    }

    pub fn open(&self, sealed: &[u8], place: &str) -> Option<Zeroizing<Vec<u8>>> {
        let (&VERSION, sealed) = sealed.split_first()? else {
            return None;
        };
        let (nonce, sealed) = sealed.split_first_chunk::<NONCE_LEN>()?;
        let mut data = Zeroizing::new(sealed.to_vec());
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let opened = self
            .records
            .open_in_place(nonce, Aad::from(place), &mut data);
        let length = opened.ok()?.len();
        data.truncate(length);
        Some(data)
    }

    /// What was in `localStorage`, by its real names. Values from before there was encryption are
    /// taken as they are; a sealed copy of the same is newer.
    pub fn records(&self, stored: Vec<(String, String)>) -> BTreeMap<String, String> {
        let (sealed, plain): (Vec<_>, Vec<_>) = stored
            .into_iter()
            .filter(|(name, _)| name != BOOT)
            .partition(|(name, _)| name.starts_with(BLINDED_NAME));
        let plain = plain.into_iter().filter_map(|(name, value)| {
            let value = match value.strip_prefix(SEALED_ALONE) {
                Some(sealed) => self.open_text(sealed, &name)?,
                None if value.starts_with(SEALED) => return None,
                None => value,
            };
            Some((name, value))
        });
        let sealed = sealed.into_iter().filter_map(|(name, value)| {
            let opened = self.open_text(value.strip_prefix(SEALED)?, &name)?;
            let Named { k, v } = serde_json::from_str(&opened).ok()?;
            Some((k, v))
        });
        plain.chain(sealed).collect()
    }

    fn open_text(&self, sealed: &str, place: &str) -> Option<String> {
        let opened = self.open(&STANDARD.decode(sealed).ok()?, place)?;
        String::from_utf8(opened.to_vec()).ok()
    }
}
