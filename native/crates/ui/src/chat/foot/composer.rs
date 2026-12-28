//! Where messages are written.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_app::actions::Action;
use snowdrop_core::Subscription;
use snowdrop_core::backend::{Feature, OutgoingPoll};
use snowdrop_core::commands::key_layer::{TextSelection, TextSurface};
use snowdrop_core::stores::ui::Modal;
use snowdrop_plugins::VimMode;
use snowdrop_view::compose::{Around, Back, Composer as Model, Outcome, Phase};
use snowdrop_view::menu::composer_menu;

use super::mode::ModePill;
use super::recorder::{Does, DraftBar, RecorderBar};
use super::tray::Tray;

use crate::boxed;
use crate::chat::writing::{Field, LinkBar, Press};
use crate::chat::{Here, To};
use crate::context::Context;
use crate::emoji;
use crate::icon::Shape;
use crate::menu::{self, Menu, Side};
use crate::parts::{color_class, holds_focus, icon_button, set_expanded};
use crate::picking::{Pasted, Wanted, as_file, is_web_page, look_at, pasted};
use crate::popover::At;
use crate::stickers;
use crate::style::Mark;
use crate::vim::{self, Following};

/// How much of the window's height the text takes before it scrolls.
const TALLEST: f64 = 0.5;
/// Between the emoji button and the picker, in px at 100%.
const GAP: f64 = 8.0;

/// How long the clipboard may take.
const ANSWERS: Duration = Duration::from_secs(5);

pub struct Composer {
    pub root: gtk::Box,
    inner: Rc<Inner>,
    surface: Rc<dyn TextSurface>,
    _tray: Tray,
    _watching: Vec<Subscription>,
    _vim: Following,
}

struct Inner {
    here: Here,
    model: Model,
    field: Rc<Field>,
    shell: gtk::Box,
    error: gtk::Label,
    reply: ReplyBar,
    _preview: LinkBar,
    stickers: gtk::Button,
    /// Of emojis or stickers, while it is open.
    picker: glib::WeakRef<gtk::Popover>,
    emoji: gtk::Button,
    typing: Typing,
    mode: ModePill,
    /// The field with its buttons.
    line: gtk::Box,
    space: gtk::Box,
    voice: RefCell<Voice>,
}

/// What a voice note puts in place of the field.
#[derive(Default)]
enum Voice {
    #[default]
    Nothing,
    Recorder(Box<RecorderBar>),
    Draft(Box<DraftBar>),
}

impl Voice {
    fn root(&self) -> Option<&gtk::Box> {
        match self {
            Self::Nothing => None,
            Self::Recorder(bar) => Some(&bar.root),
            Self::Draft(bar) => Some(&bar.root),
        }
    }
}

struct ReplyBar {
    root: gtk::Box,
    name: gtk::Label,
    cancel: gtk::Button,
}

/// Its height is always there, so that nothing moves when someone types.
struct Typing {
    root: gtk::Box,
    dots: gtk::Box,
    text: gtk::Label,
}

impl ReplyBar {
    fn new() -> Self {
        let name = gtk::Label::builder()
            .css_classes(["reply-name"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let text = gtk::Box::builder()
            .css_classes(["line"])
            .hexpand(true)
            .build();
        text.append(&gtk::Label::new(Some("Replying to")));
        text.append(&name);
        let cancel = icon_button(Shape::X, "Cancel reply", "small");
        let root = gtk::Box::builder().css_classes(["reply-bar"]).build();
        root.hook("reply-bar");
        root.append(&text);
        root.append(&cancel);
        Self { root, name, cancel }
    }
}

impl Typing {
    fn new() -> Self {
        let dots = gtk::Box::builder()
            .css_classes(["typing-dots"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .valign(gtk::Align::Center)
            .build();
        for _ in 0..3 {
            let dot = gtk::Box::builder().css_classes(["typing-dot"]).build();
            dots.append(&dot);
        }
        let text = crate::parts::line("typing-text");
        let root = gtk::Box::builder().css_classes(["typing-line"]).build();
        root.hook("typing-line");
        root.append(&dots);
        root.append(&text);
        Self { root, dots, text }
    }

    fn draw(&self, text: Option<&str>) {
        self.dots.set_visible(text.is_some());
        self.text.set_text(text.unwrap_or_default());
    }
}

fn error_line() -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["composer-error"])
        .accessible_role(gtk::AccessibleRole::Alert)
        .wrap(true)
        .xalign(0.0)
        .visible(false)
        .build()
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

/// A button beside the text.
fn tool(shape: Shape, label: &str, class: &str) -> gtk::Button {
    let button = icon_button(shape, label, "composer-button");
    button.add_css_class(class);
    button.set_valign(gtk::Align::End);
    button
}

impl Composer {
    pub fn new(here: &Here) -> Self {
        let context = &here.context;
        let order = Rc::clone(&context.order);
        let staging = context.staging.clone();
        let microphone = Rc::clone(&context.microphone);
        let model = Model::new(&context.app, here.chat.clone(), order, staging, microphone);
        let line = gtk::Box::builder().css_classes(["composer-field"]).build();
        let space = column("composer-box");
        space.append(&line);
        let field = Rc::new(Field::new(context, &model.writing, &space, TALLEST));
        field.root.hook("composer-input");
        let emoji = tool(Shape::Smile, "Emoji", "composer-emoji");
        let stickers = tool(Shape::Sticker, "Stickers", "composer-stickers");
        stickers.set_visible(context.app.app().can(Feature::Stickers));
        line.append(&boxed::sign("composer-prompt", ">"));
        line.append(&field.root);
        let pill = ModePill::new();
        line.append(&pill.root);
        line.append(&stickers);
        line.append(&emoji);
        let more = tool(Shape::Ellipsis, "More options", "composer-more");
        line.append(&more);
        let reply = ReplyBar::new();
        let shell = column("composer-shell");
        shell.append(&reply.root);
        let back = Rc::downgrade(&field);
        let preview = LinkBar::new(context, &model.link, move || {
            if let Some(field) = back.upgrade() {
                field.focus();
            }
        });
        shell.append(&preview.root);
        shell.append(&space);
        let error = error_line();
        let typing = Typing::new();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.hook("composer");
        root.append(&boxed::title("message"));
        root.append(&error);
        root.append(&shell);
        root.append(&typing.root);
        let inner = Rc::new(Inner {
            here: here.clone(),
            line,
            space,
            voice: RefCell::default(),
            model,
            field,
            shell,
            error,
            reply,
            _preview: preview,
            stickers,
            picker: glib::WeakRef::new(),
            emoji,
            typing,
            mode: pill,
        });
        inner.listen();
        let this = Rc::downgrade(&inner);
        let tray = Tray::new(context, &context.staging, &here.chat, move |id| {
            if let Some(this) = this.upgrade() {
                // First: the button that was pressed goes with the file.
                this.field.focus();
                this.model.detach(id);
            }
        });
        inner.space.prepend(&tray.root);
        let this = Rc::downgrade(&inner);
        menu::on_click(&more, context, Side::TopEnd, move |_| {
            let entries = this.upgrade().map(|this| {
                let Here { context, chat, .. } = &this.here;
                composer_menu(&context.app, chat, this.model.can_record())
            });
            Menu::new("More options", entries.unwrap_or_default())
        });
        let this = Rc::downgrade(&inner);
        let around = inner.model.around.watch(Around::clone, move |around| {
            if let Some(this) = this.upgrade() {
                this.draw(around);
            }
        });
        let rows = Rc::clone(&here.rows);
        let went = inner.model.went.subscribe(move |()| rows.go_to_latest());
        let marked = inner.shell.clone();
        let linked = inner.model.link.card.watch(Option::is_some, move |shown| {
            marked.mark("link", *shown);
        });
        let voices = inner.follow_voice();
        let surface: Rc<dyn TextSurface> = Rc::new(Surface(Rc::downgrade(&inner)));
        let vim = inner.follow_vim(&surface);
        Self {
            root,
            inner,
            surface,
            _tray: tray,
            _watching: [around, went, linked].into_iter().chain(voices).collect(),
            _vim: vim,
        }
    }

    pub fn focus(&self) -> bool {
        self.inner.focus()
    }

    /// Records a voice note, if there is nothing else to send.
    pub fn record(&self) {
        self.inner.model.record();
    }

    pub fn close_picker(&self) {
        if let Some(picker) = self.inner.picker.upgrade() {
            picker.popdown();
        }
    }

    pub fn is_recording(&self) -> bool {
        self.inner.model.is_recording()
    }

    /// The address of a web page is written, as text would be.
    pub fn attach(&self, files: Vec<gio::File>) {
        if files.iter().all(is_web_page) {
            let pages: Vec<_> = files.iter().map(FileExt::uri).collect();
            self.inner.field.insert(&pages.join("\n"));
            self.inner.field.focus();
        } else {
            self.inner.attach(files);
        }
    }

    pub fn pick_files(&self) {
        let Some(window) = self.root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let this = Rc::downgrade(&self.inner);
        let chosen = move |files| {
            if let Some(this) = Weak::upgrade(&this) {
                this.attach(files);
            }
        };
        (self.inner.here.context.choose_files)(&window, Wanted::Files, Box::new(chosen));
    }

    /// Opens the dialog for a poll. The focus comes back here.
    pub fn write_poll(&self) {
        let Here { context, chat, .. } = &self.inner.here;
        self.inner.field.focus();
        context.act(&Action::Open(Modal::NewPoll(chat.clone())));
    }

    pub fn send_poll(&self, poll: OutgoingPoll) {
        self.inner.model.send_poll(poll);
    }

    pub fn field(&self) -> &gtk::Widget {
        self.inner.field.widget()
    }

    pub fn is_composing(&self) -> bool {
        self.inner.field.is_composing()
    }

    /// Its text, for what edits it by other keys.
    pub fn surface(&self) -> Rc<dyn TextSurface> {
        Rc::clone(&self.surface)
    }
}

struct Surface(Weak<Inner>);

impl TextSurface for Surface {
    fn id(&self) -> String {
        let id = self.0.upgrade().map(|this| this.here.chat.to_string());
        id.unwrap_or_default()
    }

    fn read(&self) -> TextSelection {
        let read = self.0.upgrade().map(|this| this.field.read());
        read.unwrap_or_default()
    }

    fn write(&self, next: &TextSelection) {
        if let Some(this) = self.0.upgrade() {
            this.field.write(next);
        }
    }

    fn submit(&self) {
        if let Some(this) = self.0.upgrade() {
            this.model.send();
        }
    }

    fn leave(&self) {
        if let Some(this) = self.0.upgrade() {
            this.leave();
        }
    }

    fn copy(&self, text: &str) {
        if let Some(this) = self.0.upgrade() {
            this.field.widget().clipboard().set_text(text);
        }
    }

    fn set_suggestions_enabled(&self, enabled: bool) {
        if let Some(this) = self.0.upgrade() {
            this.field.set_suggestions_enabled(enabled);
        }
    }
}

impl Inner {
    fn focus(&self) -> bool {
        match &*self.voice.borrow() {
            Voice::Nothing => self.field.focus(),
            Voice::Recorder(bar) => bar.focus(),
            Voice::Draft(bar) => bar.focus(),
        }
    }

    // Vim mode

    fn follow_vim(self: &Rc<Self>, surface: &Rc<dyn TextSurface>) -> Following {
        let context = &self.here.context;
        let draws = |context: &Context| {
            let (this, context) = (Rc::downgrade(self), context.clone());
            move || {
                if let Some(this) = this.upgrade() {
                    this.draw_mode(vim::mode(&context).as_ref());
                }
            }
        };
        let tells = |tell: fn(&VimMode, &Rc<dyn TextSurface>)| {
            let (context, surface) = (context.clone(), Rc::clone(surface));
            move || {
                if let Some(vim) = vim::mode(&context) {
                    tell(&vim, &surface);
                }
            }
        };
        self.field.on_moved(draws(context));
        self.field.on_composing(tells(VimMode::composing));
        let field = self.field.widget();
        let focus = gtk::EventControllerFocus::new();
        let focused = tells(VimMode::focused);
        focus.connect_enter(move |_| focused());
        field.add_controller(focus);
        // The field keeps clicks to itself, so this one only listens.
        let clicks = gtk::EventControllerLegacy::new();
        clicks.set_propagation_phase(gtk::PropagationPhase::Capture);
        let clicked = Rc::new(tells(VimMode::clicked));
        clicks.connect_event(move |_, event| {
            if event.event_type() == gdk::EventType::ButtonRelease {
                // Once the field is done with it.
                let clicked = Rc::clone(&clicked);
                glib::idle_add_local_once(move || clicked());
            }
            glib::Propagation::Proceed
        });
        field.add_controller(clicks);
        let (this, surface) = (Rc::downgrade(self), Rc::clone(surface));
        vim::follow(context, move |vim| {
            let Some(here) = this.upgrade() else {
                return Vec::new();
            };
            if let Some(vim) = vim.filter(|_| here.field.widget().has_focus()) {
                vim.focused(&surface);
            }
            here.draw_mode(vim);
            let this = Weak::clone(&this);
            let changed = vim.map(|vim| {
                let shown = vim.clone();
                vim.changed().subscribe(move |()| {
                    if let Some(this) = this.upgrade() {
                        this.draw_mode(Some(&shown));
                    }
                })
            });
            changed.into_iter().collect()
        })
    }

    fn draw_mode(&self, vim: Option<&VimMode>) {
        let shown = vim.and_then(|vim| vim.shown(self.here.chat.as_str()));
        self.mode.draw(shown.as_ref(), self.field.widget());
        let mode = shown.map(|shown| (shown.mode, shown.cursor));
        self.field.draw_block(mode);
    }

    // Voice notes

    fn follow_voice(self: &Rc<Self>) -> [Subscription; 2] {
        let draws = || {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    this.draw_voice();
                }
            }
        };
        let (staged, draw) = (draws(), draws());
        let staging = &self.model.staging;
        [
            self.model.recording.subscribe(draw),
            staging.watch(&self.here.chat, move |_| staged()),
        ]
    }

    fn draw_voice(self: &Rc<Self>) {
        let now = self.model.recording.get();
        let staged = self.model.staging.voice(&self.here.chat);
        match (&*self.voice.borrow(), &staged) {
            (Voice::Recorder(bar), _) if now.phase != Phase::Idle => {
                bar.draw(&now);
                return;
            }
            (Voice::Draft(bar), Some(staged)) if bar.id == staged.id => return,
            (Voice::Nothing, None) if now.phase == Phase::Idle => return,
            _ => {}
        }
        let window = self.space.root().and_downcast::<gtk::Window>();
        let next = match (window, staged) {
            (Some(window), _) if now.phase != Phase::Idle => {
                let bar = RecorderBar::new(&self.here.context, &window, &self.does_recording());
                bar.draw(&now);
                Voice::Recorder(Box::new(bar))
            }
            (_, Some(staged)) => {
                let Here { context, chat, .. } = &self.here;
                let bar = DraftBar::new(context, chat, &staged, &self.does_draft());
                bar.map_or(Voice::Nothing, |bar| Voice::Draft(Box::new(bar)))
            }
            _ => Voice::Nothing,
        };
        drop(now);
        // The focus goes along, and to a recording that begins from wherever it was.
        let takes_focus = matches!(next, Voice::Recorder(_)) || holds_focus(&self.space);
        let has_field = matches!(next, Voice::Nothing);
        if let Some(root) = next.root() {
            self.space.append(root);
        }
        let before = self.voice.replace(next);
        if has_field {
            self.line.set_visible(true);
        }
        if takes_focus {
            self.focus();
        }
        if !has_field {
            self.line.set_visible(false);
        }
        if let Some(root) = before.root() {
            self.space.remove(root);
        }
    }

    /// What a button does with the composer.
    fn does(self: &Rc<Self>, what: fn(&Self)) -> Rc<dyn Fn()> {
        let this = Rc::downgrade(self);
        Rc::new(move || {
            if let Some(this) = this.upgrade() {
                what(&this);
            }
        })
    }

    fn does_recording(self: &Rc<Self>) -> Does {
        Does {
            cancel: self.does(|this| this.model.cancel_recording()),
            send: self.does(|this| this.model.finish_recording(Outcome::Send)),
            leave: self.does(|this| this.model.finish_recording(Outcome::Keep)),
            escape: self.does(|this| {
                // From wherever it is, the focus goes to what comes of it.
                this.focus();
                this.model.stop_recording();
            }),
        }
    }

    fn does_draft(self: &Rc<Self>) -> Does {
        Does {
            cancel: self.does(|this| {
                let voice = this.model.staging.voice(&this.here.chat);
                if let Some(voice) = voice {
                    this.model.detach(voice.id);
                }
            }),
            send: self.does(|this| this.model.send()),
            leave: Rc::new(|| {}),
            escape: self.does(Self::leave),
        }
    }

    /// Nothing comes of it if the user goes to another chat before the files were looked at.
    fn attach(self: &Rc<Self>, files: Vec<gio::File>) {
        self.field.focus();
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (picked, problem) = look_at(files).await;
            let Some(this) = this.upgrade() else { return };
            this.model.attach(picked);
            if let Some(problem) = problem {
                this.model.say(problem);
            }
        });
    }

    fn paste(self: &Rc<Self>, clipboard: &gdk::Clipboard) {
        let (this, clipboard) = (Rc::downgrade(self), clipboard.clone());
        glib::spawn_future_local(async move {
            // Whoever copied it is asked for it, and may not answer.
            let found = glib::future_with_timeout(ANSWERS, pasted(&clipboard)).await;
            let Some(here) = this.upgrade() else { return };
            match found {
                Ok(Ok(Pasted::Files(files))) => here.attach(files),
                Ok(Ok(Pasted::Text)) => here.field.paste_text(&clipboard),
                Ok(Ok(Pasted::Picture(picture))) => {
                    drop(here);
                    let file = as_file(picture).await;
                    if let Some((this, file)) = this.upgrade().zip(file) {
                        this.model.attach(vec![file]);
                    }
                }
                Err(_) => {
                    let why = "Clipboard did not respond. Try copying again.";
                    here.model.say(why);
                }
                Ok(Err(error)) => {
                    log::warn!("the clipboard can't be read: {:?}", error.domain());
                    here.model
                        .say("Couldn't read the clipboard. Try copying again.");
                }
            }
        });
    }

    fn draw(&self, around: &Around) {
        self.field.set_label(&around.placeholder, true);
        self.typing.draw(around.typing.as_deref());
        let error = around.error.as_deref().unwrap_or_default();
        let is_new = !error.is_empty() && self.error.text() != error;
        self.error.set_text(error);
        self.error.set_visible(!error.is_empty());
        if is_new {
            let priority = gtk::AccessibleAnnouncementPriority::High;
            self.error.announce(error, priority);
        }
        let answers = around.answers.as_ref();
        self.shell.mark("reply", answers.is_some());
        self.reply.root.set_visible(answers.is_some());
        if let Some(answers) = answers {
            self.reply.name.set_text(&answers.name);
            let color = color_class(answers.color.as_deref().unwrap_or_default());
            self.reply.name.set_css_classes(&["reply-name", &color]);
        }
    }

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.field.on_press(move |press| {
            let this = this.upgrade();
            this.is_some_and(|this| this.pressed(press))
        });
        let this = Rc::downgrade(self);
        self.field.on_paste(move |clipboard| {
            if let Some(this) = this.upgrade() {
                this.paste(clipboard);
            }
        });
        let cancel = |this: &Weak<Self>| {
            if let Some(this) = this.upgrade() {
                this.field.focus();
                this.model.cancel_answer();
            }
        };
        let this = Rc::downgrade(self);
        self.reply.cancel.connect_clicked(move |_| cancel(&this));
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gtk::gdk::Key::Escape;
            if is_escape {
                cancel(&this);
            }
            is_escape.into()
        });
        self.reply.root.add_controller(keys);
        let this = Rc::downgrade(self);
        self.stickers.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.pick_sticker();
            }
        });
        let this = Rc::downgrade(self);
        self.emoji.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.pick_emoji();
            }
        });
    }

    fn pressed(&self, press: Press) -> bool {
        match press {
            Press::Send => self.model.send(),
            Press::Up => {
                let Some(edited) = self.model.edit_last() else {
                    return false;
                };
                self.here.rows.reveal(&edited);
            }
            Press::Escape => self.leave(),
        }
        true
    }

    fn leave(&self) {
        match self.model.leave() {
            Back::ToAnswered(message) => self.here.rows.return_to(&message),
            Back::ToNewest => self.here.rows.step_to(To::Last),
        }
    }

    /// Marks a button as the one whose picker is open. What this gives is for when it closed.
    fn opens(self: &Rc<Self>, button: &gtk::Button) -> impl FnOnce() + 'static {
        button.mark("active", true);
        set_expanded(button, true);
        let (this, button) = (Rc::downgrade(self), button.clone());
        move || {
            button.mark("active", false);
            set_expanded(&button, false);
            if let Some(this) = this.upgrade() {
                this.field.focus();
            }
        }
    }

    fn above(&self) -> At {
        #[allow(clippy::cast_possible_truncation, reason = "a gap")]
        let gap = (GAP * self.here.context.scale()).round() as i32;
        At::AboveEnd(gap)
    }

    fn pick_emoji(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let picker = emoji::open_with_own(
            &self.here.context,
            self.emoji.upcast_ref(),
            self.above(),
            move |emoji| {
                if let Some(this) = this.upgrade() {
                    this.field.insert(emoji);
                }
            },
            self.opens(&self.emoji),
        );
        self.picker.set(picker.as_ref());
    }

    fn pick_sticker(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let picker = stickers::open(
            &self.here.context,
            &self.here.chat,
            self.stickers.upcast_ref(),
            self.above(),
            move |sticker| {
                if let Some(this) = this.upgrade() {
                    this.model.send_sticker(sticker);
                }
            },
            self.opens(&self.stickers),
        );
        self.picker.set(picker.as_ref());
    }
}
