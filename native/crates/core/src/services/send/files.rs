//! The user's own files that nothing else has: they show while a message goes out.

use std::cell::RefCell;
use std::collections::HashMap;

use super::draft::{file_id, preview_id};
use crate::backend::{OutgoingContent, OutgoingFile, SendInput};

/// By the id of the attachment that shows each.
#[derive(Debug, Default)]
pub(super) struct LocalFiles(RefCell<HashMap<String, OutgoingFile>>);

impl LocalFiles {
    pub fn get(&self, id: &str) -> Option<OutgoingFile> {
        self.0.borrow().get(id).cloned()
    }

    pub fn put(&self, id: String, file: OutgoingFile) {
        self.0.borrow_mut().insert(id, file);
    }

    /// Those of a message on its way.
    pub fn hold(&self, nonce: &str, input: &SendInput) {
        let OutgoingContent::Text(text) = &input.content else {
            return;
        };
        for (at, file) in text.files.iter().enumerate() {
            self.put(file_id(nonce, at), file.clone());
        }
        if let Some(image) = text.preview.as_ref().and_then(|p| p.image.as_ref()) {
            self.put(preview_id(nonce), image.clone());
        }
    }

    pub fn remove(&self, id: &str) {
        self.0.borrow_mut().remove(id);
    }

    /// Nothing shows that message as pending any more.
    pub fn release(&self, nonce: &str) {
        let ours = |id: &String| {
            let rest = id
                .strip_prefix(nonce)
                .and_then(|rest| rest.strip_prefix('-'));
            rest.is_some_and(|r| r == "preview" || r.bytes().all(|b| b.is_ascii_digit()))
        };
        self.0.borrow_mut().retain(|id, _| !ours(id));
    }
}
