//! Who we know: ourselves, contacts and the chats list, looking people up, and what the user says
//! about them (requests, blocking, safety numbers).

use std::rc::Rc;

use futures_util::future::join;
use indexmap::IndexMap;
use serde_json::json;
use snowdrop_core::Result;
use snowdrop_core::backend::{
    AvatarChange, Feature, IdentityTrust, Lookup, PhonePrivacy, PhonePrivacyChange, ProfileUpdate,
    RequestAnswer, SafetyNumber,
};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::ConversationKind;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::color::color_for_id;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId};

use crate::errors::failure;
use crate::media::decode_base64;
use crate::params::{Params, profile_params};
use crate::rpc::{Call, call_detailed, invalid_response, send_error};
use crate::session::Session;
use crate::wire;

fn params(value: serde_json::Value) -> Params {
    match value {
        serde_json::Value::Object(params) => params,
        _ => Params::new(),
    }
}

impl Session {
    pub async fn me(self: &Rc<Self>) -> Contact {
        self.contacts_soon().await;
        let id = self.me_id();
        let number = self.identity.borrow().number().map(str::to_owned);
        let known = self
            .directory
            .borrow()
            .contacts()
            .find(|c| c.is_self)
            .cloned();
        let mut me = known.unwrap_or_else(|| Contact {
            name: number.clone().unwrap_or_else(|| "You".to_owned()),
            color: color_for_id(id.as_str()),
            id,
            is_self: true,
            ..Contact::default()
        });
        me.number = me.number.or(number);
        me
    }

    pub async fn contacts(self: &Rc<Self>) -> Vec<Contact> {
        let (archive, _) = self.archive_for_listing().await;
        self.contacts_soon().await;
        let mut all: IndexMap<ContactId, Contact> = archive
            .map(|a| self.archive_people(&a))
            .unwrap_or_default()
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect();
        for contact in self.directory.borrow().contacts() {
            all.insert(contact.id.clone(), contact.clone());
        }
        all.retain(|id, c| !c.is_self && !self.is_self(id.as_str()));
        all.into_values().collect()
    }

    /// Every chat: those the phone's history has, then groups, then direct chats.
    pub async fn conversations(self: &Rc<Self>) -> Result<Vec<Conversation>> {
        let (groups, ()) = join(self.load_groups(false), self.contacts_soon()).await;
        groups?;
        let peers: Vec<(String, i64)> = self
            .peers
            .borrow()
            .entries()
            .map(|(peer, at)| (peer.to_owned(), at))
            .collect();
        let mut live: IndexMap<ConversationId, Conversation> = self
            .directory
            .borrow()
            .groups()
            .map(|g| (g.id.clone(), g.clone()))
            .collect();
        for (peer, at) in &peers {
            let chat = self.direct_conversation(peer, *at);
            live.insert(chat.id.clone(), chat);
        }
        let (archive, unreadable) = self.archive_for_listing().await;
        let mut only_in_history = Vec::new();
        if let Some(archive) = archive {
            for mut old in archive.directory.conversations()? {
                let latest = match archive.directory.chat_id(&old.id)? {
                    Some(chat) => self.archive_latest(&archive, chat).await?,
                    None => None,
                };
                if let Some(chat) = live.get_mut(&old.id) {
                    chat.last_activity_at = chat.last_activity_at.max(latest.unwrap_or(0));
                    chat.history_archived = old.history_archived;
                    chat.history_has_messages = latest.is_some();
                } else if let Some(at) = latest {
                    old.last_activity_at = at;
                    old.history_has_messages = true;
                    only_in_history.push(old);
                }
            }
        }
        if unreadable {
            for chat in live.values_mut() {
                if chat.kind == ConversationKind::Direct {
                    chat.history_unreadable = true;
                }
            }
        }
        log::debug!(
            "listing {} chats, {} of them only in the history",
            live.len() + only_in_history.len(),
            only_in_history.len()
        );
        only_in_history.extend(live.into_values());
        Ok(only_in_history)
    }

    pub async fn look_up(&self, query: RecipientQuery) -> Result<Lookup> {
        let (name, value) = match &query {
            RecipientQuery::Phone(number) => ("recipient", number),
            RecipientQuery::Username(username) => ("username", username),
        };
        let request = params(json!({ name: [value] }));
        let reply = match self.call(Call::new("getUserStatus", request)).await {
            Ok(reply) => reply,
            Err(error) if error.kind == ErrorKind::RateLimited => return Ok(Lookup::RateLimited),
            Err(error) => return Err(error),
        };
        if !reply.is_array() {
            return Err(invalid_response("getUserStatus", false));
        }
        let row = wire::user_statuses(&reply).into_iter().next();
        let Some((row, uuid)) = row
            .filter(|r| r.is_registered)
            .and_then(|r| r.uuid.clone().map(|uuid| (r, uuid)))
        else {
            return Ok(Lookup::NotRegistered);
        };
        let number = row.number.clone().or_else(|| match &query {
            RecipientQuery::Phone(number) => Some(number.clone()),
            RecipientQuery::Username(_) => None,
        });
        let username = row.username.clone().or_else(|| match &query {
            RecipientQuery::Username(username) => Some(username.clone()),
            RecipientQuery::Phone(_) => None,
        });
        self.identity
            .borrow_mut()
            .learn_pair(Some(&uuid), number.as_deref());
        self.peers
            .borrow_mut()
            .learn_pair(Some(&uuid), number.as_deref());
        self.save_peers();
        let id = if self.is_self(&uuid) {
            self.me_id()
        } else {
            ContactId::from(self.peers.borrow().resolve(&uuid))
        };
        let name = self.directory.borrow().contact(&id).map(|c| c.name.clone());
        Ok(Lookup::Found {
            id,
            number,
            username,
            name,
        })
    }

    pub async fn update_profile(self: &Rc<Self>, update: ProfileUpdate) -> Result<Contact> {
        self.call(Call::new("updateProfile", profile_params(&update)?))
            .await?;
        self.load_contacts(true).await;
        let mut me = self.me().await;
        let media = match update.avatar {
            AvatarChange::Keep => return Ok(me),
            AvatarChange::Remove => None,
            AvatarChange::Set(media) => Some(media),
        };
        // signal-cli has stored the photo; show what was just set at once.
        let who = AvatarRef::Contact(me.id.clone());
        self.files.prime_avatar(&who, media, self.now());
        // Newer than any given out, so that a shown one is asked for again.
        let version = self
            .now()
            .max(self.env.avatar_version.get() + 1)
            .max(me.avatar_version.unwrap_or(0) + 1);
        self.env.avatar_version.set(version);
        me.avatar_version = Some(version);
        Ok(me)
    }

    pub async fn phone_privacy(&self) -> Result<PhonePrivacy> {
        if !self.env.features.get().has(Feature::PhonePrivacy) {
            return Err(failure(
                ErrorKind::User,
                "This signal-cli can't report your phone's privacy settings.",
            ));
        }
        let reply = self
            .call(Call::new("getConfiguration", Params::new()))
            .await?;
        wire::phone_privacy(&reply).ok_or_else(|| invalid_response("getConfiguration", false))
    }

    pub async fn update_phone_privacy(&self, change: PhonePrivacyChange) -> Result<()> {
        if !self.env.features.get().has(Feature::PhonePrivacy) {
            return Err(failure(
                ErrorKind::User,
                "This signal-cli can't change your phone's privacy settings.",
            ));
        }
        let mut request = Params::new();
        let set = [
            ("readReceipts", change.read_receipts),
            ("typingIndicators", change.typing_indicators),
            ("linkPreviews", change.link_previews),
        ];
        for (name, value) in set {
            if let Some(value) = value {
                request.insert(name.to_owned(), value.into());
            }
        }
        if request.is_empty() {
            return Ok(());
        }
        self.call(Call::new("updateConfiguration", request)).await?;
        Ok(())
    }

    pub async fn sync_contacts(self: &Rc<Self>) -> Result<()> {
        self.call(Call::new("sendSyncRequest", Params::new()))
            .await?;
        let ((), groups) = join(self.load_contacts(true), self.load_groups(true)).await;
        groups
    }

    /// A call whose error says more than its kind.
    async fn told(&self, method: &str, request: Params) -> Result<()> {
        let account = self.account.as_deref();
        let call = Call::new(method, request);
        call_detailed(&self.env.runtime, &*self.env.transport, account, call)
            .await
            .map_err(send_error)?;
        Ok(())
    }

    pub async fn answer_request(
        self: &Rc<Self>,
        chat: &ConversationId,
        answer: RequestAnswer,
    ) -> Result<()> {
        let mut request = self.target(chat)?;
        if request.contains_key("noteToSelf") {
            return Ok(());
        }
        let kind = match answer {
            RequestAnswer::Accept => "accept",
            RequestAnswer::Delete => "delete",
        };
        request.insert("type".to_owned(), kind.into());
        self.told("sendMessageRequestResponse", request).await?;
        match chat.parts() {
            Some((ConversationKind::Group, group)) => {
                if answer == RequestAnswer::Delete {
                    let quit = params(json!({ "groupId": group, "delete": true }));
                    if let Err(error) = self.call(Call::new("quitGroup", quit)).await {
                        log::warn!("leaving a deleted group request failed: {error}");
                    }
                    self.directory.borrow_mut().invalidate_groups();
                }
            }
            _ => self.load_contacts_behind(true),
        }
        Ok(())
    }

    pub async fn set_blocked(self: &Rc<Self>, chat: &ConversationId, blocked: bool) -> Result<()> {
        let Some((kind, target)) = chat.parts() else {
            return Err(failure(ErrorKind::User, "Not a conversation id"));
        };
        if kind == ConversationKind::Direct && self.is_self(target) {
            return Ok(());
        }
        let name = if kind == ConversationKind::Group {
            "groupId"
        } else {
            "recipient"
        };
        let method = if blocked { "block" } else { "unblock" };
        self.told(method, params(json!({ name: [target] }))).await?;
        self.load_contacts_behind(true);
        let session = Rc::clone(self);
        self.behind(async move {
            if let Err(error) = session.load_groups(true).await {
                log::warn!("listing the groups after blocking failed: {error}");
            }
        });
        Ok(())
    }

    pub async fn safety_number(&self, contact: &ContactId) -> Result<Option<SafetyNumber>> {
        let request = params(json!({ "number": contact }));
        let reply = self.call(Call::new("listIdentities", request)).await?;
        if !reply.is_array() {
            return Err(invalid_response("listIdentities", false));
        }
        let rows = wire::identities(&reply);
        let id = contact.as_str();
        let row = rows
            .iter()
            .find(|r| r.uuid.as_deref() == Some(id) || r.number.as_deref() == Some(id))
            .or_else(|| rows.first());
        Ok(row.and_then(|row| {
            let digits = row.safety_number.clone().filter(|d| !d.is_empty())?;
            let trust = match row.trust_level.as_str() {
                "TRUSTED_VERIFIED" => IdentityTrust::Verified,
                "TRUSTED_UNVERIFIED" => IdentityTrust::Default,
                _ => IdentityTrust::Untrusted,
            };
            let qr = row
                .scannable_safety_number
                .as_deref()
                .and_then(decode_base64);
            Some(SafetyNumber { digits, qr, trust })
        }))
    }

    pub async fn verify_identity(&self, contact: &ContactId, digits: &str) -> Result<()> {
        let request = params(json!({ "recipient": contact, "verifiedSafetyNumber": digits }));
        self.call(Call::new("trust", request)).await?;
        Ok(())
    }

    pub async fn approve_identity(&self, contact: &ContactId) -> Result<()> {
        let request = params(json!({ "recipient": contact, "trustAllKnownKeys": true }));
        self.call(Call::new("trust", request)).await?;
        Ok(())
    }
}
