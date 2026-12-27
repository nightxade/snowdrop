//! The page about how writing and the window behave.

use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_view::settings::phone::PhoneSetting;

use super::rows::{Content, Row, Tone, Way};
use crate::context::Context;
use crate::controls::Switch;

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    let row = Row::new(context, "behaviour.enter", Way::Beside);
    let row = page.segments(
        context,
        row,
        &[(true, "Enter"), (false, "Shift+Enter")],
        |s| s.behaviour.enter_to_send,
        |s, on| s.behaviour.enter_to_send = on,
    );
    section.add(&row);
    page.watch(
        context,
        |s| s.behaviour.enter_to_send,
        move |&sends| {
            row.say(if sends {
                "Enter sends; Shift+Enter starts a new line."
            } else {
                "Shift+Enter sends; Enter starts a new line."
            });
        },
    );
    section.add(&page.switch(
        context,
        "behaviour.focusComposerOnOpen",
        "When you open a conversation from the switcher, a notification or a keyboard shortcut, put \
         the cursor in the message box instead of on the newest message. Clicking or pressing Enter \
         on a conversation in the sidebar always keeps focus there. Ignored in Vim mode, which \
         always lands on the message list — use i/a/I/A/gi for the composer.",
        |s| s.behaviour.focus_composer_on_open,
        |s, on| s.behaviour.focus_composer_on_open = on,
    ));
    section.add(&page.switch(
        context,
        "behaviour.markdown",
        "Turns **bold**, *italic*, ~~strike~~, `code` and ||spoilers|| into real Signal formatting \
         when you send.",
        |s| s.behaviour.markdown,
        |s, on| s.behaviour.markdown = on,
    ));
    if context.app.link_previews.is_some() {
        section.add(&followed(
            context,
            &mut page,
            PhoneSetting::LinkPreviews,
            "behaviour.linkPreviews",
            "When a message you're writing has a link, Snowdrop fetches that page's title, \
             description and image directly from this device and attaches them, the same way Signal \
             Desktop does — so the site sees this device's IP address, as it would if you opened the \
             link. If the HTTPS_PROXY environment variable is set, the fetch goes through that proxy \
             instead. You'll see what was found before it sends, and can remove it. Off, nothing is \
             ever fetched — you can still see previews other people send you, since those never \
             involve your device contacting anything.",
        ));
    }
    if context.has_tray {
        section.add(&page.switch(
            context,
            "behaviour.closeToTray",
            "Closing the window hides Snowdrop behind its tray icon instead of quitting — messages \
             keep syncing and notifications keep working. Use Quit Snowdrop from the tray icon's \
             menu to actually exit.",
            |s| s.behaviour.close_to_tray,
            |s, on| s.behaviour.close_to_tray = on,
        ));
    }
    page
}

/// A switch for something the phone may decide.
pub fn followed(
    context: &Context,
    page: &mut Content,
    setting: PhoneSetting,
    id: &str,
    about: &str,
) -> Row {
    let switch = Switch::alone("", false);
    let row = Row::new(context, id, Way::Beside)
        .about(about)
        .with(&switch.root);
    let app = Rc::clone(&context.app);
    switch.on_change(move |on| setting.change(&app, on));
    let draw = {
        let (app, row) = (Rc::downgrade(&context.app), row.clone());
        Rc::new(move || {
            let Some(app) = app.upgrade() else { return };
            let now = setting.now(&app);
            switch.set(now.is_on);
            switch.root.set_sensitive(!now.is_pending);
            row.note(Tone::Info, now.note);
        })
    };
    draw();
    let again = Rc::clone(&draw);
    page.hold(context.app.stores.session.subscribe(move || again()));
    page.hold(context.app.stores.settings.subscribe(move || draw()));
    row
}
