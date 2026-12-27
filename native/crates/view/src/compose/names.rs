//! Emoji by the names people type between colons. `native/oracle/compose.golden.ts` writes
//! `names.tsv` from emojibase's data (MIT): an emoji and its names on each line.

use std::sync::LazyLock;

struct Named {
    emoji: &'static str,
    names: Vec<&'static str>,
}

static NAMED: LazyLock<Vec<Named>> = LazyLock::new(|| {
    let lines = include_str!("names.tsv").lines();
    let named = lines.filter_map(|line| {
        let mut fields = line.split('\t');
        Some(Named {
            emoji: fields.next()?,
            names: fields.collect(),
        })
    });
    named.collect()
});

/// An emoji, and the name by which it was found.
pub type Found = (&'static str, &'static str);

/// Those whose name begins so come first, the shortest before the others.
pub fn search(query: &str, most: usize) -> Vec<Found> {
    let query = query.to_lowercase();
    let mut begin: Vec<Found> = Vec::new();
    let mut contain: Vec<Found> = Vec::new();
    for Named { emoji, names } in &*NAMED {
        if let Some(name) = names.iter().find(|name| name.starts_with(&query)) {
            begin.push((emoji, name));
        } else if let Some(name) = names.iter().find(|name| name.contains(&query)) {
            contain.push((emoji, name));
        }
    }
    begin.sort_by_key(|(_, name)| name.len());
    begin.into_iter().chain(contain).take(most).collect()
}
