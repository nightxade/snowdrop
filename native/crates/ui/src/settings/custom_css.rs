//! The page where the user writes CSS of their own.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_theme::STYLE_HOOKS;
use snowdrop_theme::tokens::Token;
use snowdrop_view::settings::css::OwnCss;
use snowdrop_view::settings::trial::TRIAL_SECONDS;

use super::code_editor::CodeEditor;
use super::plugins::{safe_mode, safe_mode_hint, wrapped};
use super::rows::{Content, Row, Tone, Way};
use super::trial::TrialBar;
use crate::arrange::{Tiles, arranged};
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::icon::{Icon, Shape};
use crate::parts::{line, name, set_expanded};
use crate::style::Mark;

const EXAMPLE: &str = "/* Example: roomier messages and a softer mention tint */
[data-snowdrop='message'] {
  padding-block: 4px;
}

:root {
  --snowdrop-mention-bg: rgba(95, 191, 159, 0.06);
}";
/// So many of the things that were left out are listed.
const LISTED: usize = 6;

fn upright(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    if context.is_safe {
        page.around(&safe_mode(
            "this CSS isn’t applied until you open Snowdrop normally again.",
        ));
    }
    let css = Rc::new(OwnCss::new(&context.app));
    let section = page.section(None);
    let (row, editor) = writing(context, &css);
    section.add(&row);
    let hooks = Row::new(context, "custom-css.hooks", Way::Below);
    hooks.add(&reference(context));
    section.add(&hooks);
    let answers = [OwnCss::keep, OwnCss::revert].map(|answer| {
        let weak = Rc::downgrade(&css);
        Box::new(move || {
            if let Some(css) = weak.upgrade() {
                answer(&css);
            }
        }) as Box<dyn Fn()>
    });
    page.hold(TrialBar::new(
        context,
        "Keep these styles?",
        css.trial(),
        editor.field(),
        answers,
    ));
    page.hold(editor);
    page.hold(css);
    page
}

/// The editor, with what became of the CSS below it.
fn writing(context: &Context, css: &Rc<OwnCss>) -> (Row, Rc<CodeEditor>) {
    let row = Row::new(context, "custom-css.editor", Way::Below);
    row.say_markup(&format!(
        "Applied live, a moment after you stop typing, then kept only when you press Keep: after \
         {TRIAL_SECONDS} seconds your CSS goes back to what you last kept. Tab indents; press Esc \
         to Tab out. {}",
        safe_mode_hint("something here")
    ));
    let editor = Rc::new(CodeEditor::new("Custom CSS", EXAMPLE));
    editor.put(&css.draft());
    let writes = upright("css-writes");
    writes.append(&editor.root);
    let state = line("css-state");
    state.set_accessible_role(gtk::AccessibleRole::Status);
    state.set_hexpand(true);
    let reset = button("", Variant::Ghost);
    reset.add_css_class("small");
    let inside = gtk::Box::builder().css_classes(["with-icon"]).build();
    inside.append(&Icon::new(Shape::RotateCcw, 14));
    inside.append(&gtk::Label::new(Some("Reset")));
    reset.set_child(Some(&inside));
    name(&reset, "Reset");
    let foot = gtk::Box::builder().css_classes(["css-foot"]).build();
    foot.append(&state);
    foot.append(&reset);
    writes.append(&foot);
    row.add(&writes);
    let left_out = wrapped("css-left-out", "");
    left_out.set_visible(false);

    let draw = {
        let (row, editor, reset) = (row.clone(), Rc::downgrade(&editor), reset.downgrade());
        let (css, left_out) = (Rc::downgrade(css), left_out.clone());
        move || {
            let (Some(css), Some(reset)) = (css.upgrade(), reset.upgrade()) else {
                return;
            };
            state.set_text(&css.state());
            let problem = css.problem();
            row.note_with(Shape::TriangleAlert, Tone::Warning, problem.as_deref());
            let missing = css.left_out();
            left_out.set_visible(!missing.is_empty());
            left_out.set_text(&says(&missing));
            let draft = css.draft();
            reset.set_sensitive(!draft.is_empty());
            // What was refused or taken back goes from the field too, though not while that is
            // still telling of its change.
            let editor = editor.clone();
            if editor
                .upgrade()
                .is_some_and(|editor| editor.text() != draft)
            {
                glib::idle_add_local_once(move || {
                    if let Some(editor) = editor.upgrade() {
                        editor.put(&css.draft());
                    }
                });
            }
        }
    };
    draw();
    row.add(&left_out);
    css.on_change(draw);
    let weak = Rc::downgrade(css);
    editor.on_change(move |text| {
        if let Some(css) = weak.upgrade() {
            css.write(text);
        }
    });
    let (weak, with, field) = (Rc::downgrade(css), context.clone(), editor.field().clone());
    reset.connect_clicked(move |_| ask_to_clear(&with, &weak, &field));
    (row, editor)
}

/// What GTK has no counterpart for.
fn says(missing: &[String]) -> String {
    let mut says = "Left out, as this version of Snowdrop can’t do it:".to_owned();
    for line in missing.iter().take(LISTED) {
        says.push('\n');
        says.push_str(line);
    }
    if missing.len() > LISTED {
        says += "\nand ";
        says += &(missing.len() - LISTED).to_string();
        says += " more";
    }
    says
}

fn ask_to_clear(context: &Context, css: &std::rc::Weak<OwnCss>, field: &gtk::Widget) {
    let question = Ask {
        title: "Clear your custom CSS?",
        body: "All of it is deleted, with no undo.",
        confirm: "Clear CSS",
        busy: "Clear CSS",
        manner: Manner::Danger,
    };
    let (css, field) = (css.clone(), field.downgrade());
    ask(context, &question, move || {
        if let Some(css) = css.upgrade() {
            css.clear();
        }
        // "Reset" has nothing left to do, so it can't have the keyboard back.
        let field = field.clone();
        glib::idle_add_local_once(move || {
            if let Some(field) = field.upgrade() {
                field.grab_focus();
            }
        });
        Box::pin(std::future::ready(Ok(())))
    });
}

/// What a style sheet can name, folded away.
fn reference(context: &Context) -> gtk::Box {
    let root = upright("css-help");
    let head = gtk::Box::builder().css_classes(["css-help-line"]).build();
    let closed = Icon::new(Shape::ChevronRight, 16);
    let opened = Icon::new(Shape::ChevronDown, 16);
    head.append(&closed);
    head.append(&opened);
    head.append(&gtk::Label::new(Some("Stable selectors and tokens")));
    let opens = gtk::Button::builder()
        .css_classes(["css-help-head"])
        .child(&head)
        .build();
    root.append(&opens);
    let body = upright("css-help-body");
    let says = |markup: &str| {
        let label = wrapped("css-help-text", "");
        label.set_markup(markup);
        label
    };
    body.append(&says(
        "Class names change between versions; these don’t. Target regions with \
         <tt>[data-snowdrop='name']</tt>:",
    ));
    let with = context.clone();
    let tiles = Tiles {
        narrowest: 260.0,
        gap: 16.0,
        scale: Rc::new(move || with.scale()),
    };
    let hooks = arranged("css-hooks", tiles);
    for (hook, what) in STYLE_HOOKS {
        let what = glib::markup_escape_text(what);
        hooks.append(&says(&format!("<tt>{hook}</tt>  {what}")));
    }
    body.append(&hooks);
    let some = Token::ALL.iter().take(6);
    let some: Vec<_> = some
        .map(|token| format!("<tt>{}</tt>", token.css_var()))
        .collect();
    body.append(&says(&format!(
        "Colours, spacing and type are custom properties named <tt>--snowdrop-*</tt>, e.g. {} ({} \
         in all). The root element also carries <tt>data-theme</tt> and <tt>data-theme-kind</tt>.",
        some.join(", "),
        Token::ALL.len()
    )));
    root.append(&body);
    let draw = move |head: &gtk::Button, open: bool| {
        body.set_visible(open);
        closed.set_visible(!open);
        opened.set_visible(open);
        head.mark("open", open);
        set_expanded(head, open);
    };
    draw(&opens, false);
    opens.connect_clicked(move |head| draw(head, !head.has_css_class("data-open")));
    root
}
