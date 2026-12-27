//! The page about what makes the app easier to use.

use snowdrop_theme::engine::ReducedMotion;

use super::rows::{Content, Row, Way};
use super::slider::Slider;
use crate::context::Context;
use crate::parts::name;

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    let is_still = context.desktop_is_still;
    let row = Row::new(context, "a11y.motion", Way::Beside).about(&format!(
        "Turns off animations and transitions. Your system currently {}.",
        if is_still {
            "asks for reduced motion"
        } else {
            "allows motion"
        }
    ));
    section.add(&page.segments(
        context,
        row,
        &[
            (ReducedMotion::System, "System"),
            (ReducedMotion::On, "On"),
            (ReducedMotion::Off, "Off"),
        ],
        |s| s.appearance.reduced_motion,
        |s, motion| s.appearance.reduced_motion = motion,
    ));
    section.add(&page.switch(
        context,
        "a11y.focus",
        "A thicker outline in the strongest text colour, ringed with the background, so keyboard \
         focus is easy to find on any surface.",
        |s| s.appearance.strong_focus,
        |s, on| s.appearance.strong_focus = on,
    ));
    section.add(&page.switch(
        context,
        "a11y.targets",
        "Conversation rows, member rows and icon buttons grow to at least 36–44px.",
        |s| s.appearance.large_targets,
        |s, on| s.appearance.large_targets = on,
    ));
    let slider = Slider::new((0.0, 100.0), 5.0, |value| format!("{value}%"));
    let row = Row::new(context, "a11y.saturation", Way::Beside)
        .about("Tones down colour across the app, avatars and accent included.")
        .with(&slider.root);
    name(&slider.scale, "Saturation");
    let store = context.app.stores.settings.clone();
    slider.on_change(5.0, move |percent| {
        store.update(|s| s.appearance.saturation = percent / 100.0);
    });
    page.watch(
        context,
        |s| (s.appearance.saturation * 100.0).round(),
        move |&percent| slider.set(percent),
    );
    section.add(&row);
    page
}
