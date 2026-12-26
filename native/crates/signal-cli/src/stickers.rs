//! Sticker images and packs. A sticker that only came with imported history needs its pack
//! registered from the archive's own copy of the key first.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::join_all;
use snowdrop_core::Result;
use snowdrop_core::backend::{Feature, Media, PackSticker, StickerPack};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::message::StickerContent;

use crate::errors::failure;
use crate::params::Params;
use crate::rpc::{Call, invalid_response};
use crate::session::Session;
use crate::wire;

#[derive(Default)]
pub(crate) struct Memory {
    /// Installed packs whose download was already asked for.
    fetch_tried: RefCell<HashSet<String>>,
}

fn is_hex(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn pack_params(name: &str, value: &str) -> Params {
    let mut params = Params::new();
    params.insert(name.to_owned(), value.into());
    params
}

fn pack_sticker(sticker: &wire::PackSticker) -> PackSticker {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a sticker's number; saturating is what is wanted"
    )]
    let id = sticker.id as u32;
    PackSticker {
        id,
        emoji: sticker.emoji.clone(),
        image: None,
    }
}

fn pack(row: wire::StickerPack) -> Option<StickerPack> {
    let cover = row.cover.as_ref().or_else(|| row.stickers.first())?;
    Some(StickerPack {
        cover: pack_sticker(cover),
        stickers: row.stickers.iter().map(pack_sticker).collect(),
        id: row.pack_id,
        title: row.title,
        author: row.author,
        installed: row.installed,
    })
}

impl Session {
    async fn register_history_pack(&self, sticker: &StickerContent) -> Result<bool> {
        let Some(backup) = sticker
            .backup_attachment
            .as_ref()
            .filter(|_| self.history_sticker_pack)
        else {
            return Ok(false);
        };
        let params = pack_params("id", &backup.id);
        self.call(Call::new("registerHistoryStickerPack", params))
            .await?;
        Ok(true)
    }

    /// The image, registering the pack and trying again if it is not known. A daemon may also
    /// download a pack on the first call that needs it and still fail that call.
    pub async fn sticker(self: &Rc<Self>, sticker: &StickerContent, fresh: bool) -> Result<Media> {
        let first = match self.sticker_image(sticker, fresh).await {
            Ok(media) => return Ok(media),
            Err(first) => first,
        };
        let retries = match self.register_history_pack(sticker).await {
            Ok(true) => 2,
            Ok(false) => 1,
            Err(error) => {
                log::warn!("sticker pack registration failed: {error}");
                return Err(first);
            }
        };
        for _ in 0..retries {
            if let Ok(media) = self.sticker_image(sticker, fresh).await {
                return Ok(media);
            }
        }
        // The first failure names the real cause.
        log::warn!("a sticker could not be fetched: {first}");
        Err(first)
    }

    async fn pack_list(&self) -> Result<Vec<wire::StickerPack>> {
        let reply = self
            .call(Call::new("listStickerPacks", Params::new()))
            .await?;
        if !reply.is_array() {
            return Err(invalid_response("listStickerPacks", false));
        }
        Ok(wire::sticker_packs(&reply))
    }

    /// The installed packs. One whose files never came is fetched once per connection.
    pub async fn sticker_packs(&self) -> Result<Vec<StickerPack>> {
        let installed = |packs: Vec<wire::StickerPack>| -> Vec<wire::StickerPack> {
            packs.into_iter().filter(|p| p.installed).collect()
        };
        let mut packs = installed(self.pack_list().await?);
        let unfetched: Vec<String> = {
            let tried = self.stickers.fetch_tried.borrow();
            packs
                .iter()
                .filter(|p| p.stickers.is_empty() && !tried.contains(&p.pack_id))
                .map(|p| p.pack_id.clone())
                .collect()
        };
        if !unfetched.is_empty() {
            self.stickers
                .fetch_tried
                .borrow_mut()
                .extend(unfetched.iter().cloned());
            let fetch = unfetched.iter().map(|id| {
                let mut params = pack_params("packId", id);
                params.insert("stickerId".to_owned(), 0.into());
                // Best effort: the next listing says what there is.
                self.call(Call::new("getSticker", params))
            });
            join_all(fetch).await;
            packs = installed(self.pack_list().await?);
        }
        let mut packs: Vec<StickerPack> = packs
            .into_iter()
            .filter(|p| !p.stickers.is_empty() && is_hex(&p.pack_id))
            .filter_map(pack)
            .collect();
        packs.sort_by_cached_key(|p| (p.title.to_lowercase(), p.title.clone()));
        Ok(packs)
    }

    pub async fn sticker_pack(self: &Rc<Self>, sticker: &StickerContent) -> Result<StickerPack> {
        if !is_hex(&sticker.pack_id) {
            return Err(failure(
                ErrorKind::User,
                "This sticker pack can't be shown.",
            ));
        }
        // Registers and downloads; the listing below says whether the pack is usable.
        let _ = self.sticker(sticker, false).await;
        self.pack_list()
            .await?
            .into_iter()
            .find(|p| p.pack_id == sticker.pack_id && !p.stickers.is_empty())
            .and_then(pack)
            .ok_or_else(|| failure(ErrorKind::User, "This sticker pack is not available."))
    }

    pub async fn install_sticker_pack(&self, sticker: &StickerContent) -> Result<()> {
        if !self.env.features.get().has(Feature::StickerPackInstall) {
            return Err(failure(
                ErrorKind::User,
                "Installing sticker packs needs a newer signal-cli.",
            ));
        }
        if !is_hex(&sticker.pack_id) {
            return Err(failure(
                ErrorKind::User,
                "This sticker pack can't be installed.",
            ));
        }
        self.register_history_pack(sticker).await?;
        let params = pack_params("packId", &sticker.pack_id);
        self.call(Call::new("installKnownStickerPack", params).within(60))
            .await?;
        self.stickers
            .fetch_tried
            .borrow_mut()
            .remove(&sticker.pack_id);
        Ok(())
    }
}
