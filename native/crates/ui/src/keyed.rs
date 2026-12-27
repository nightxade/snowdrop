//! A box whose children follow a list: each keeps its widget, and with it the focus, for as long
//! as its key is there.

use std::collections::HashMap;
use std::hash::Hash;

use gtk::prelude::*;

/// Something drawn from a model.
pub trait Drawn<M> {
    fn root(&self) -> gtk::Widget;
    fn draw(&self, model: &M);
}

#[derive(Debug)]
pub struct Keyed<K, W> {
    parent: gtk::Box,
    shown: Vec<(K, W)>,
    /// The widgets of these.
    roots: Vec<gtk::Widget>,
}

impl<K: Clone + Eq + Hash, W> Keyed<K, W> {
    pub const fn new(parent: gtk::Box) -> Self {
        Self {
            parent,
            shown: Vec::new(),
            roots: Vec::new(),
        }
    }

    pub fn roots(&self) -> &[gtk::Widget] {
        &self.roots
    }

    pub fn shown(&self) -> &[(K, W)] {
        &self.shown
    }

    /// Puts them in another order until the next `show`: at each place the one that was `order` there.
    pub fn arrange(&self, order: &[usize]) {
        let mut last: Option<gtk::Widget> = None;
        for root in order.iter().filter_map(|at| self.roots.get(*at)) {
            if root.prev_sibling() != last {
                self.parent.reorder_child_after(root, last.as_ref());
            }
            last = Some(root.clone());
        }
    }

    /// What was known as `from` is from now on known as `to`.
    pub fn rename(&mut self, from: &K, to: K) {
        if let Some((key, _)) = self.shown.iter_mut().find(|(key, _)| key == from) {
            *key = to;
        }
    }

    /// Shows `models` in their order, with `make` for what is new.
    pub fn show<'m, M: 'm>(
        &mut self,
        models: impl IntoIterator<Item = (K, &'m M)>,
        make: impl Fn(&M) -> W,
    ) where
        W: Drawn<M>,
    {
        let mut before: HashMap<K, W> = std::mem::take(&mut self.shown).into_iter().collect();
        self.roots.clear();
        let mut last: Option<gtk::Widget> = None;
        for (key, model) in models {
            let widget = before.remove(&key).unwrap_or_else(|| make(model));
            widget.draw(model);
            let root = widget.root();
            if root.parent().is_none() {
                self.parent.insert_child_after(&root, last.as_ref());
            } else if root.prev_sibling() != last {
                self.parent.reorder_child_after(&root, last.as_ref());
            }
            self.roots.push(root.clone());
            last = Some(root);
            self.shown.push((key, widget));
        }
        for gone in before.into_values() {
            self.parent.remove(&gone.root());
        }
    }
}
