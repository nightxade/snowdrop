//! A chat's media gallery: which parts of a message go on which tab, grouped by date. Shared so
//! that storage, which finds the messages, and the interface agree on what a tab holds.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::attachments::{AttachmentKind, attachment_kind};
use crate::ids::Millis;
use crate::message::{Attachment, LinkPreview, Message, MessageKind};
use crate::time::{DAY, DateFormat, local_date, start_of_day, start_of_month};

/// Media is images and video; audio includes voice notes; files are everything else attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GalleryKind {
    Media,
    Audio,
    Files,
    Links,
}

#[derive(Clone, Copy, Debug)]
pub enum GalleryContent<'a> {
    Attachment(&'a Attachment),
    Link(&'a LinkPreview),
}

#[derive(Debug)]
pub struct GalleryItem<'a> {
    /// Stable per part of a message.
    pub key: String,
    pub message: &'a Message,
    pub content: GalleryContent<'a>,
}

fn matches(attachment: &Attachment, tab: GalleryKind) -> bool {
    matches!(
        (tab, attachment_kind(attachment)),
        (
            GalleryKind::Media,
            AttachmentKind::Image | AttachmentKind::Video
        ) | (GalleryKind::Audio, AttachmentKind::Audio)
            | (GalleryKind::Files, AttachmentKind::File)
    )
}

/// Only `http` and `https`, in any case (the long s folds to `s`).
fn is_web_link(preview: &LinkPreview) -> bool {
    let mut chars = preview.url.chars();
    if !"http"
        .chars()
        .all(|want| chars.next().is_some_and(|c| c.eq_ignore_ascii_case(&want)))
    {
        return false;
    }
    let rest = chars.as_str();
    rest.strip_prefix(['s', 'S', 'ſ'])
        .unwrap_or(rest)
        .starts_with("://")
}

fn shows_nothing(message: &Message) -> bool {
    message.deleted || message.kind != MessageKind::Normal
}

/// A message's items for a tab, in the order they appear in it.
pub fn gallery_items_of(message: &Message, tab: GalleryKind) -> Vec<GalleryItem<'_>> {
    if shows_nothing(message) {
        return Vec::new();
    }
    if tab == GalleryKind::Links {
        return message
            .previews
            .iter()
            .flatten()
            .filter(|p| is_web_link(p))
            .enumerate()
            .map(|(at, preview)| GalleryItem {
                key: format!("{}\0link\0{at}", message.id),
                message,
                content: GalleryContent::Link(preview),
            })
            .collect();
    }
    message
        .attachments
        .iter()
        .filter(|a| matches(a, tab))
        .map(|attachment| GalleryItem {
            key: format!("{}\0{}", message.id, attachment.id),
            message,
            content: GalleryContent::Attachment(attachment),
        })
        .collect()
}

pub fn has_gallery_items(message: &Message, tab: GalleryKind) -> bool {
    !shows_nothing(message)
        && if tab == GalleryKind::Links {
            message.previews.iter().flatten().any(is_web_link)
        } else {
            message.attachments.iter().any(|a| matches(a, tab))
        }
}

/// Newest first, which is the order the sections come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    YearMonth,
}

#[derive(Debug)]
pub struct GallerySection<'a> {
    pub kind: SectionKind,
    /// Year and month (from 0) as `year * 100 + month`, for an earlier month.
    pub month: Option<i32>,
    pub label: String,
    pub items: Vec<GalleryItem<'a>>,
}

impl GallerySection<'_> {
    /// Unique within a grouping.
    pub fn key(&self) -> String {
        match (self.kind, self.month) {
            (SectionKind::Today, _) => "today".to_owned(),
            (SectionKind::Yesterday, _) => "yesterday".to_owned(),
            (SectionKind::ThisWeek, _) => "thisWeek".to_owned(),
            (SectionKind::ThisMonth, _) => "thisMonth".to_owned(),
            (SectionKind::YearMonth, month) => format!("month:{}", month.unwrap_or_default()),
        }
    }
}

/// By when each was received: today, yesterday, the last seven days, this month, then a section
/// per earlier month, newest first.
pub fn group_gallery_by_date<'a>(
    mut items: Vec<GalleryItem<'a>>,
    now: Millis,
    format: &DateFormat,
) -> Vec<GallerySection<'a>> {
    let zone = format.zone();
    // A day starts at its midnight, which belongs to it.
    let today = start_of_day(now, zone);
    let starts = [
        (SectionKind::Today, today),
        (
            SectionKind::Yesterday,
            today.and_then(|today| start_of_day(today - 1, zone)),
        ),
        (
            SectionKind::ThisWeek,
            start_of_day(now.saturating_sub(7 * DAY), zone),
        ),
        (SectionKind::ThisMonth, start_of_month(now, zone)),
    ];

    items.sort_by_key(|item| Reverse(item.message.received_at));
    let mut sections: BTreeMap<(SectionKind, Reverse<i32>), Vec<GalleryItem<'a>>> = BTreeMap::new();
    for item in items {
        let at = item.message.received_at;
        let recent = starts
            .iter()
            .find(|(_, start)| start.is_some_and(|start| at >= start));
        let place = if let Some(&(kind, _)) = recent {
            (kind, Reverse(0))
        } else {
            let month = local_date(at, zone)
                .map_or(0, |(year, month, _)| year * 100 + i32::from(month) - 1);
            (SectionKind::YearMonth, Reverse(month))
        };
        sections.entry(place).or_default().push(item);
    }

    sections
        .into_iter()
        .map(|((kind, Reverse(month)), items)| {
            let label = match kind {
                SectionKind::Today => "Today".to_owned(),
                SectionKind::Yesterday => "Yesterday".to_owned(),
                SectionKind::ThisWeek => "This Week".to_owned(),
                SectionKind::ThisMonth => "This Month".to_owned(),
                SectionKind::YearMonth => items
                    .first()
                    .map_or_else(String::new, |i| format.month_heading(i.message.received_at)),
            };
            GallerySection {
                kind,
                month: (kind == SectionKind::YearMonth).then_some(month),
                label,
                items,
            }
        })
        .collect()
}
