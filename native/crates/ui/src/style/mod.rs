//! What everything looks like: Snowdrop's own look under the theme and the user's CSS.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;
use snowdrop_core::stores::settings::{self, Settings};
use snowdrop_core::{Store, Subscription};
use snowdrop_theme::engine::{Appearance, ReducedMotion};
use snowdrop_theme::gtk_css;

/// The look of the parts, in web CSS so that it is scaled and themed like everything else.
pub const LOOK: &str = concat!(
    include_str!("base.css"),
    include_str!("rail.css"),
    include_str!("sidebar.css"),
    include_str!("chat.css"),
    include_str!("overlays.css"),
    include_str!("dialogs.css"),
    include_str!("settings.css"),
    include_str!("viewer.css"),
    include_str!("first.css"),
    include_str!("boxed.css"),
);

/// Takes the desktop's own theme off everything but the title bar.
const RESET: &str = ".sd-app, .sd-app * { all: unset; }";

/// GTK's own widgets, which no theme names.
const OF_GTK: &str = include_str!("gtk.css");

/// The one part that nothing the user wrote reaches.
const OF_TRIAL: &str = include_str!("trial.css");

/// Above the `gtk.css` a user may have for all apps: Snowdrop has its own.
const PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;

/// The window's style. Dropping it takes it off the display again.
pub struct Style {
    _watching: Subscription,
    display: gdk::Display,
    providers: [gtk::CssProvider; 5],
    desktop: gtk::Settings,
    os_reduced_motion: bool,
}

impl Drop for Style {
    fn drop(&mut self) {
        for provider in &self.providers {
            gtk::style_context_remove_provider_for_display(&self.display, provider);
        }
        self.desktop
            .set_gtk_enable_animations(!self.os_reduced_motion);
    }
}

impl fmt::Debug for Style {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Style").finish_non_exhaustive()
    }
}

/// The settings that decide it.
#[derive(Clone, PartialEq)]
struct Chosen(Appearance);

impl Chosen {
    fn of(settings: &Settings, safe_mode: bool) -> Self {
        let settings::Appearance {
            theme_id,
            accent,
            shell,
            font_size,
            zoom,
            saturation,
            reduced_motion,
            strong_focus,
            large_targets,
            ..
        } = settings.appearance.clone();
        Self(Appearance {
            theme_id,
            accent,
            shell,
            font_size: font_size.into(),
            zoom,
            saturation,
            reduced_motion,
            strong_focus,
            large_targets,
            custom_css: if safe_mode {
                String::new()
            } else {
                settings.custom_css.clone()
            },
            plugin_css: String::new(),
            extra_themes: if safe_mode {
                Vec::new()
            } else {
                let own = settings.custom_themes.iter();
                own.map(snowdrop_theme::custom::CustomTheme::to_theme)
                    .collect()
            },
        })
    }
}

impl Style {
    /// Dresses `window`, now and whenever the settings change. `safe_mode` leaves out what the
    /// user wrote.
    pub fn follow(window: &gtk::Window, settings: &Store<Settings>, safe_mode: bool) -> Self {
        let display = gtk::prelude::WidgetExt::display(window);
        let [reset, elements, own, provider, trial] =
            std::array::from_fn(|_| gtk::CssProvider::new());
        reset.load_from_string(RESET);
        own.load_from_string(OF_GTK);
        trial.load_from_string(OF_TRIAL);
        // The reset gives way to everything of ours, however little that names.
        let layers = [
            (&reset, 0),
            (&elements, 1),
            (&own, 2),
            (&provider, 2),
            (&trial, 3),
        ];
        for (provider, above) in layers {
            gtk::style_context_add_provider_for_display(&display, provider, PRIORITY + above);
        }
        let desktop = window.settings();
        // As the desktop has it; from here on the window's own answer is in its place.
        let os_reduced_motion = !desktop.is_gtk_enable_animations();

        let providers = [&reset, &elements, &own, &provider, &trial].map(Clone::clone);
        let (changes, window) = (desktop.clone(), window.downgrade());
        let given: Rc<RefCell<Vec<String>>> = Rc::default();
        let watching = settings.watch(
            move |settings| Chosen::of(settings, safe_mode),
            move |Chosen(appearance)| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let sheet = gtk_css::stylesheet(appearance, LOOK, os_reduced_motion);
                provider.load_from_string(&sheet.css);
                elements.load_from_string(&sheet.elements);
                let classes = gtk_css::window_classes(appearance);
                for class in given.replace(classes.clone()) {
                    window.remove_css_class(&class);
                }
                for class in classes {
                    window.add_css_class(&class);
                }
                let still = match appearance.reduced_motion {
                    ReducedMotion::System => os_reduced_motion,
                    ReducedMotion::On => true,
                    ReducedMotion::Off => false,
                };
                changes.set_gtk_enable_animations(!still);
            },
        );
        Self {
            _watching: watching,
            display,
            providers,
            desktop,
            os_reduced_motion,
        }
    }
}

/// Puts a class of a style hook or a state on a widget, or takes it away.
pub trait Mark: IsA<gtk::Widget> {
    /// Marks it as the part of the app that `[data-snowdrop='hook']` names.
    fn hook(&self, hook: &str) {
        self.add_css_class(&gtk_css::hook_class(hook));
    }

    /// Sets the state that `[data-state]` names.
    fn mark(&self, state: &str, on: bool) {
        let class = gtk_css::attribute_class(&format!("data-{state}"), None);
        if on {
            self.add_css_class(&class);
        } else {
            self.remove_css_class(&class);
        }
    }

    /// Sets the state that `[data-state='value']` names, in place of another value.
    fn mark_as(&self, state: &str, value: &str) {
        let name = format!("data-{state}");
        let any = format!("{name}-");
        let before = self.css_classes();
        for old in before.iter().filter(|class| class.starts_with(&any)) {
            self.remove_css_class(old);
        }
        self.add_css_class(&gtk_css::attribute_class(&name, None));
        self.add_css_class(&gtk_css::attribute_class(&name, Some(value)));
    }
}

impl<W: IsA<gtk::Widget>> Mark for W {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_the_look_is_lost_in_translation() {
        let sheet = gtk_css::stylesheet(&Appearance::default(), LOOK, false);
        assert_eq!(sheet.problems, []);
    }
}
