//! Changing, making and leaving groups.

use std::rc::Rc;

use serde_json::json;
use snowdrop_core::Result;
use snowdrop_core::backend::{Event, GroupChange, Media, NewGroup};
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::ConversationId;
use snowdrop_domain::ConversationKind;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;

use crate::errors::failure;
use crate::messaging::millis;
use crate::params::{Params, data_uri, group_change_params, new_group_params, reassigned};
use crate::rpc::{Call, invalid_response};
use crate::session::Session;
use crate::wire;
use snowdrop_domain::group_lines::{describe_group_change, timer_sentence};

/// Uploading a photo and telling the members takes a while.
const GROUP_TIMEOUT_SECS: u64 = 60;

fn group_id(chat: &ConversationId) -> Result<&str> {
    match chat.parts() {
        Some((ConversationKind::Group, id)) => Ok(id),
        _ => Err(failure(ErrorKind::User, "That is not a group.")),
    }
}

fn params(value: serde_json::Value) -> Params {
    match value {
        serde_json::Value::Object(params) => params,
        _ => Params::new(),
    }
}

impl Session {
    pub async fn set_expire_timer(
        self: &Rc<Self>,
        chat: &ConversationId,
        seconds: u32,
    ) -> Result<()> {
        let Some((kind, target)) = chat.parts() else {
            return Err(failure(ErrorKind::User, "Not a conversation id"));
        };
        if kind == ConversationKind::Direct {
            // It takes one recipient, and not a list like most.
            let recipient = self.peers.borrow().address_for(target).map(str::to_owned);
            let recipient = recipient.ok_or_else(reassigned)?;
            let extra = params(json!({ "recipient": recipient, "expiration": seconds }));
            let reply = self.call(Call::new("updateContact", extra)).await?;
            let at = self.told_at(&reply);
            self.apply_timer(chat, seconds);
            let line = timer_sentence(Some("You"), seconds);
            self.emit_line(chat, &self.self_id(), at, line, "timer");
            return Ok(());
        }
        let extra = params(json!({ "groupId": target, "expiration": seconds }));
        let reply = self.call(Call::new("updateGroup", extra)).await?;
        let at = self.told_at(&reply);
        let before = self.directory.borrow().group(chat).cloned();
        if let Some(before) = before {
            let mut after = before.clone();
            after.expire_timer_sec = seconds;
            self.directory.borrow_mut().set_group(after.clone());
            self.emit(&Event::ConversationUpdated(Box::new(after.clone())));
            self.say_what_we_changed(chat, Some(&before), &after, at);
        }
        Ok(())
    }

    /// When a change was made, as the reply says.
    fn told_at(&self, reply: &serde_json::Value) -> Millis {
        let at = reply.get("timestamp").and_then(serde_json::Value::as_f64);
        at.map_or_else(|| self.now(), millis)
    }

    fn say_what_we_changed(
        &self,
        chat: &ConversationId,
        before: Option<&Conversation>,
        after: &Conversation,
        at: Millis,
    ) {
        let lines = match before {
            None => vec!["You updated the group.".to_owned()],
            Some(before) => {
                describe_group_change(before, after, Some("You"), &|id| self.name_of(id), true)
            }
        };
        if !lines.is_empty() {
            self.emit_line(chat, &self.self_id(), at, lines.join(" "), "group");
        }
    }

    /// The group as listed now, `None` when that can't be had.
    async fn listed(&self, raw: &str) -> Option<Conversation> {
        match self.fetch_group(raw).await {
            Ok(group) => group,
            Err(error) => {
                log::warn!("listing a changed group failed: {error}");
                self.directory.borrow_mut().invalidate_groups();
                None
            }
        }
    }

    /// signal-cli lists no group photos, so one we set is kept from here.
    fn keep_group_avatar(&self, chat: &ConversationId, avatar: &Media) -> Option<Conversation> {
        let url = data_uri(&avatar.content_type, "avatar", &avatar.bytes).ok()?;
        let group = self.directory.borrow_mut().remember_group_avatar(chat, url);
        let who = AvatarRef::Group(chat.clone());
        self.files
            .prime_avatar(&who, Some(avatar.clone()), self.now());
        group
    }

    pub async fn update_group(&self, chat: &ConversationId, change: GroupChange) -> Result<()> {
        let raw = group_id(chat)?;
        let request = group_change_params(raw, &change)?;
        let before = self.directory.borrow().group(chat).cloned();
        let call = Call::new("updateGroup", request).within(GROUP_TIMEOUT_SECS);
        let reply = self.call(call).await?;
        let at = self.told_at(&reply);
        wire::group_result(&reply).ok_or_else(|| invalid_response("updateGroup", false))?;
        let mut after = self.listed(raw).await.or_else(|| before.clone());
        if let Some(avatar) = &change.avatar {
            after = self.keep_group_avatar(chat, avatar).or(after);
        }
        if let Some(after) = after {
            self.emit(&Event::ConversationUpdated(Box::new(after.clone())));
            self.say_what_we_changed(chat, before.as_ref(), &after, at);
        }
        Ok(())
    }

    pub async fn create_group(&self, group: NewGroup) -> Result<Conversation> {
        let call = Call::new("updateGroup", new_group_params(&group)?).within(GROUP_TIMEOUT_SECS);
        let reply = self.call(call).await?;
        let at = self.told_at(&reply);
        let reply =
            wire::group_result(&reply).ok_or_else(|| invalid_response("updateGroup", false))?;
        let Some(raw) = reply.group_id.filter(|id| !id.is_empty()) else {
            return Err(failure(
                ErrorKind::InvalidResponse,
                "signal-cli did not say which group it made.",
            ));
        };
        let Some(mut made) = self.fetch_group(&raw).await? else {
            return Err(failure(
                ErrorKind::InvalidResponse,
                "The new group could not be read.",
            ));
        };
        let chat = made.id.clone();
        if let Some(avatar) = &group.avatar {
            made = self.keep_group_avatar(&chat, avatar).unwrap_or(made);
        }
        self.emit(&Event::ConversationUpdated(Box::new(made.clone())));
        let line = "You created the group.".to_owned();
        self.emit_line(&chat, &self.self_id(), at, line, "group");
        Ok(made)
    }

    pub async fn leave_group(
        &self,
        chat: &ConversationId,
        new_admins: &[snowdrop_domain::ContactId],
    ) -> Result<()> {
        let raw = group_id(chat)?;
        let before = self.directory.borrow().group(chat).cloned();
        let mut request = params(json!({ "groupId": raw }));
        if !new_admins.is_empty() {
            request.insert("admin".to_owned(), json!(new_admins));
        }
        let call = Call::new("quitGroup", request).within(GROUP_TIMEOUT_SECS);
        let reply = self.call(call).await?;
        let at = self.told_at(&reply);
        let left = self.directory.borrow_mut().mark_left(raw);
        self.save_left(&left);
        let after = match self.listed(raw).await {
            Some(after) => Some(after),
            None => before.map(|before| {
                let me = self.me_id();
                self.directory.borrow_mut().left_conversation(&before, &me)
            }),
        };
        if let Some(after) = after {
            self.emit(&Event::ConversationUpdated(Box::new(after)));
        }
        let line = "You left the group.".to_owned();
        self.emit_line(chat, &self.self_id(), at, line, "group");
        Ok(())
    }
}
