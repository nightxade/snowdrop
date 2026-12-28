//! What the app is made of, and the fine print.

use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::signal_cli::Places;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Something the app is built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: &'static str,
    pub version: &'static str,
    pub licence: &'static str,
    pub url: &'static str,
}

/// By name. The list is written by `oracle/licences.golden.ts`.
pub fn packages() -> impl Iterator<Item = Package> {
    include_str!("licences.tsv").lines().filter_map(|line| {
        let mut parts = line.split('\t');
        Some(Package {
            name: parts.next()?,
            version: parts.next()?,
            licence: parts.next()?,
            url: parts.next()?,
        })
    })
}

/// A few words for a link: the name of the file, or of the site where there is none.
pub fn link_label(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let last = rest.split('/').rfind(|part| !part.is_empty());
    last.unwrap_or(rest)
}

/// The signal-cli that Snowdrop runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalCli {
    pub about: String,
    /// The page of its release.
    pub release: Option<String>,
    pub places: Places,
    pub legal: &'static str,
}

const LEGAL_DOWNLOADED: &str = "Snowdrop talks to signal-cli (GPL-3.0). The first time it runs, \
    Snowdrop downloads it directly from its own authors’ releases and runs it as a separate \
    program on your computer; none of its code is part of Snowdrop.";
/// Where Snowdrop downloaded none.
pub const LEGAL: &str = "Snowdrop talks to signal-cli (GPL-3.0), which runs as a separate program \
    on your computer; none of its code is included.";

/// `None` where signal-cli can't run.
pub fn signal_cli(app: &Rc<Snowdrop>) -> impl Future<Output = Option<SignalCli>> + use<> {
    let care = app.signal_cli.clone();
    async move {
        let care = care?;
        let version = care.installed().await.and_then(|it| it.version);
        let places = care.places();
        Some(match version {
            Some(version) => SignalCli {
                about: format!(
                    "Snowdrop downloaded signal-cli {version} from its own release the first time \
                     it ran, and runs it as a separate program. signal-cli is free software under \
                     the GNU General Public License v3."
                ),
                release: care.release().ok().map(|release| release.page()),
                places,
                legal: LEGAL_DOWNLOADED,
            },
            None => SignalCli {
                about: "Snowdrop runs the signal-cli you installed, as a separate program."
                    .to_owned(),
                release: None,
                places,
                legal: LEGAL,
            },
        })
    }
}
