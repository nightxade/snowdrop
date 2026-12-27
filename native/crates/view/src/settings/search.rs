//! Finds settings: every word must be in what a page or something on it is called. Close is not
//! enough, or "font" would find "notifications".

use std::collections::HashSet;

use snowdrop_app::Snowdrop;
use snowdrop_domain::search_text::{fold_text, folded_terms};
use snowdrop_plugins::ALL;

use super::pages::Page;

/// What a search found on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub page: Page,
    /// The page itself was meant, so everything on it is shown.
    pub whole: bool,
    pub entries: HashSet<String>,
}

struct Searched {
    page: Page,
    text: String,
    entries: Vec<(String, String)>,
}

/// What there is to find.
pub struct Index(Vec<Searched>);

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index").finish_non_exhaustive()
    }
}

/// The pages there are now: those of a plugin only while it runs.
pub fn pages(app: &Snowdrop) -> Vec<Page> {
    let there = |page: &Page| page.plugin().is_none_or(|id| app.plugins.is_running(id));
    Page::ALL.iter().copied().filter(there).collect()
}

fn text<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    fold_text(&words.into_iter().collect::<Vec<_>>().join(" "))
}

impl Index {
    pub fn new(app: &Snowdrop) -> Self {
        let mut all: Vec<_> = pages(app).into_iter().map(Searched::new).collect();
        for searched in &mut all {
            let title = searched.page.info().title;
            match searched.page {
                Page::Plugins => searched.entries.extend(ALL.iter().map(|plugin| {
                    let words = [title, plugin.name, plugin.description];
                    let words = words.into_iter().chain(plugin.tags.iter().copied());
                    (format!("plugin.{}", plugin.id), text(words))
                })),
                Page::Keybinds => {
                    let commands = app.commands.all();
                    let shown = commands.iter().filter(|command| !command.hidden);
                    searched.entries.extend(shown.map(|command| {
                        let category = command.category.unwrap_or_default();
                        let words = [title, &command.title, category, "shortcut", "keybind"];
                        (format!("keybind.{}", command.id), text(words))
                    }));
                }
                _ => {}
            }
        }
        Self(all)
    }

    /// The pages with something that has all the words, in their order. `None` without a word.
    pub fn search(&self, query: &str) -> Option<Vec<Found>> {
        let terms = folded_terms(query);
        if terms.is_empty() {
            return None;
        }
        Some(self.0.iter().filter_map(|page| page.find(&terms)).collect())
    }
}

impl Searched {
    fn new(page: Page) -> Self {
        let info = page.info();
        let entry = |entry: &super::pages::Entry| {
            let words = [info.title, entry.label, entry.about];
            let words = words.into_iter().chain(entry.keywords.iter().copied());
            (entry.id.to_owned(), text(words))
        };
        Self {
            page,
            text: text(
                [info.title]
                    .into_iter()
                    .chain(info.keywords.iter().copied()),
            ),
            entries: info.entries.iter().map(entry).collect(),
        }
    }

    fn find(&self, terms: &[String]) -> Option<Found> {
        let whole = has_all(&self.text, terms);
        let entries: HashSet<_> = self
            .entries
            .iter()
            .filter(|(_, text)| whole || has_all(text, terms))
            .map(|(id, _)| id.clone())
            .collect();
        (whole || !entries.is_empty()).then_some(Found {
            page: self.page,
            whole,
            entries,
        })
    }
}

fn has_all(text: &str, terms: &[String]) -> bool {
    terms.iter().all(|term| has(text, term))
}

/// As typed, or without the s of a plural: "animations" finds "animation".
fn has(text: &str, term: &str) -> bool {
    let one = term.strip_suffix('s').filter(|_| term.chars().count() > 3);
    text.contains(term) || one.is_some_and(|one| text.contains(one))
}
