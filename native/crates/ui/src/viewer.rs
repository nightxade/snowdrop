//! A picture over the whole window. Left and Right go to those beside it.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::backend::Media;
use snowdrop_core::stores::ui::ChatCover;
use snowdrop_pictures::Room;
use snowdrop_view::{FileState, Frame, OnceGone, Viewer, Viewing};

use crate::behind::Behind;
use crate::context::Context;
use crate::downloads;
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, name};
use crate::picture::{Picture, Size};
use crate::plan::{Plan, Planned};
use crate::style::Mark;
use crate::theatre::Theatre;

/// What is looked at.
pub struct Run {
    pub frames: Vec<Frame>,
    /// The one to begin with.
    pub key: String,
    pub once_gone: OnceGone,
    /// Hears how many come after the one the user went to.
    pub went: Box<dyn Fn(usize)>,
}

/// How the rest of the window opens the viewer.
#[derive(Clone, Default)]
pub struct Handle(Rc<RefCell<Weak<Layer>>>);

impl Handle {
    fn layer(&self) -> Option<Rc<Layer>> {
        self.0.borrow().upgrade()
    }

    pub fn is_open(&self) -> bool {
        self.layer()
            .is_some_and(|layer| layer.open.borrow().is_some())
    }

    /// Shows pictures for as long as `from` stands for them.
    pub fn open(&self, from: &gtk::Box, run: Run) {
        if let Some(layer) = self.layer() {
            layer.show(from, run);
        }
    }

    /// What `from` stands for is another now, or gone. `now` is asked only if it is on show.
    pub fn follow(&self, from: &gtk::Box, now: impl FnOnce() -> Vec<Frame>) {
        let layer = self.layer().filter(|layer| layer.is_from(from));
        let Some(layer) = layer else { return };
        let open = layer.open.borrow().clone();
        let stays = open.is_some_and(|open| open.viewer.follow(now()));
        if stays {
            layer.draw();
            return;
        }
        // Not while the rows are being laid out.
        let from = from.downgrade();
        glib::idle_add_local_once(move || {
            if from.upgrade().is_none_or(|from| layer.is_from(&from)) {
                layer.close();
            }
        });
    }
}

pub struct Layer {
    pub root: gtk::Overlay,
    context: Context,
    behind: Behind,
    bar: gtk::Box,
    title: gtk::Label,
    caption: gtk::Label,
    save: gtk::Button,
    /// The picture in its place, or `status` instead.
    stage: gtk::Box,
    place: gtk::Box,
    plan: Planned,
    status: gtk::Box,
    says: gtk::Label,
    offer: gtk::Button,
    around: [gtk::Button; 2],
    layout: RefCell<Option<Subscription>>,
    open: RefCell<Option<Rc<Open>>>,
    /// While a video is as large as the screen.
    whole: RefCell<Option<Whole>>,
}

/// A video over the whole screen.
struct Whole {
    window: gtk::Window,
    /// The window was before, and stays so.
    was_full: bool,
    /// Hears when the desktop ends it.
    ends: glib::SignalHandlerId,
}

/// Held while it is in its place: it goes on working.
enum Shown {
    /// It is being made.
    Soon(#[allow(dead_code, reason = "held")] Soon),
    Picture(#[allow(dead_code, reason = "held")] Picture),
    Video(Theatre),
}

/// Work that ends with what holds it.
struct Soon(glib::JoinHandle<()>);

impl Drop for Soon {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Open {
    from: glib::WeakRef<gtk::Box>,
    viewer: Viewer,
    went: Box<dyn Fn(usize)>,
    /// What is in the place now, and the bytes it was made from.
    shown: RefCell<Option<(Shown, *const u8)>>,
    /// Its size, once there is something to see.
    size: Cell<Option<Size>>,
    _cover: ChatCover,
}

impl fmt::Debug for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Layer").finish_non_exhaustive()
    }
}

fn line(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

fn to_side(shape: Shape, label: &str, side: gtk::Align) -> gtk::Button {
    let button = gtk::Button::builder()
        .css_classes(["viewer-nav"])
        .child(&Icon::new(shape, 28))
        .halign(side)
        .valign(gtk::Align::Center)
        .build();
    name(&button, label);
    button
}

impl Layer {
    pub fn new(context: &Context, behind: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let (title, caption) = (line("viewer-title"), line("viewer-caption"));
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["viewer-words"])
            .hexpand(true)
            .build();
        words.append(&title);
        words.append(&caption);
        let save = icon_button(Shape::Download, "Download", "viewer-button");
        let close = icon_button(Shape::X, "Close", "viewer-button");
        let bar = gtk::Box::builder().css_classes(["viewer-bar"]).build();
        for part in [words.upcast_ref::<gtk::Widget>(), save.as_ref()] {
            bar.append(part);
        }
        bar.append(&close);

        let (place, plan) = Planned::parent("viewer-place");
        place.set_halign(gtk::Align::Fill);
        place.set_hexpand(true);
        let says = gtk::Label::builder().wrap(true).build();
        let offer = gtk::Button::builder()
            .css_classes(["button", "secondary"])
            .halign(gtk::Align::Center)
            .build();
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["viewer-status"])
            .accessible_role(gtk::AccessibleRole::Status)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        status.append(&says);
        status.append(&offer);
        let stage = gtk::Box::builder()
            .css_classes(["viewer-stage"])
            .vexpand(true)
            .build();
        stage.append(&place);
        stage.append(&status);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        column.append(&bar);
        column.append(&stage);

        let around = [
            to_side(Shape::ChevronLeft, "Previous", gtk::Align::Start),
            to_side(Shape::ChevronRight, "Next", gtk::Align::End),
        ];
        let root = gtk::Overlay::builder()
            .child(&column)
            .css_classes(["viewer"])
            .accessible_role(gtk::AccessibleRole::Dialog)
            .focusable(true)
            .visible(false)
            .build();
        root.update_property(&[Property::Modal(true)]);
        for button in &around {
            root.add_overlay(button);
        }
        let this = Rc::new(Self {
            root,
            context: context.clone(),
            behind: Behind::new(&context.around(), behind),
            bar,
            title,
            caption,
            save,
            stage,
            place,
            plan,
            status,
            says,
            offer,
            around,
            layout: RefCell::default(),
            open: RefCell::default(),
            whole: RefCell::default(),
        });
        this.listen(&close);
        // Beside the picture there is no room for them in a narrow window.
        let around = this.around.clone();
        this.layout.replace(Some(context.layout.watch(
            |layout| layout.drawer,
            move |below| {
                let place = if *below {
                    gtk::Align::End
                } else {
                    gtk::Align::Center
                };
                for button in &around {
                    button.set_valign(place);
                }
            },
        )));
        context.viewer.0.replace(Rc::downgrade(&this));
        this
    }

    fn is_from(&self, from: &gtk::Box) -> bool {
        let open = self.open.borrow();
        open.as_ref()
            .is_some_and(|open| open.from.upgrade().as_ref() == Some(from))
    }

    fn show(self: &Rc<Self>, from: &gtk::Box, run: Run) {
        if self.open.borrow().is_some() {
            return;
        }
        let this = Rc::downgrade(self);
        let changed = move || {
            if let Some(this) = this.upgrade() {
                this.draw();
            }
        };
        let viewer = Viewer::new(
            &self.context.files,
            run.frames,
            &run.key,
            run.once_gone,
            changed,
        );
        self.open.replace(Some(Rc::new(Open {
            from: from.downgrade(),
            viewer,
            went: run.went,
            shown: RefCell::default(),
            size: Cell::default(),
            _cover: ChatCover::new(&self.context.app.stores.ui),
        })));
        self.behind.note_opener();
        self.draw();
        self.root.set_visible(true);
        // Not a button of it: that would show its tooltip.
        self.root.grab_focus();
        self.behind.cut_off();
        self.behind.blur(true);
    }

    fn close(&self) {
        let Some(open) = self.open.take() else { return };
        drop(open);
        self.leave_whole();
        self.clear();
        self.behind.blur(false);
        self.behind.give_back();
        self.root.set_visible(false);
    }

    /// Gives the whole screen to the video, or takes it back.
    fn set_whole(self: &Rc<Self>, on: bool) {
        if on {
            self.enter_whole();
        } else {
            self.leave_whole();
        }
        self.draw();
    }

    fn enter_whole(self: &Rc<Self>) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let Some(window) = window.filter(|_| self.whole.borrow().is_none()) else {
            return;
        };
        let was_full = window.is_fullscreen();
        window.fullscreen();
        let this = Rc::downgrade(self);
        let ends = window.connect_fullscreened_notify(move |window| {
            if let Some(this) = this.upgrade().filter(|_| !window.is_fullscreen()) {
                this.set_whole(false);
            }
        });
        self.whole.replace(Some(Whole {
            window,
            was_full,
            ends,
        }));
    }

    fn leave_whole(&self) {
        let Some(whole) = self.whole.take() else {
            return;
        };
        whole.window.disconnect(whole.ends);
        if !whole.was_full {
            whole.window.unfullscreen();
        }
    }

    fn clear(&self) {
        while let Some(child) = self.place.first_child() {
            self.place.remove(&child);
        }
    }

    fn draw(self: &Rc<Self>) {
        let Some(open) = self.open.borrow().clone() else {
            return;
        };
        let Viewing {
            title,
            caption,
            is_one_of_many,
            is_video,
            missing,
        } = open.viewer.says();
        self.root
            .update_property(&[Property::Label(&title), Property::Description(&caption)]);
        self.title.set_text(&title);
        self.caption.set_text(&caption);
        let is_whole = self.whole.borrow().is_some();
        self.root.mark("whole", is_whole);
        self.bar.set_visible(!is_whole);
        for button in &self.around {
            button.set_visible(is_one_of_many && !is_whole);
        }
        if let Some((Shown::Video(theatre), _)) = &*open.shown.borrow() {
            theatre.set_whole(is_whole);
        }
        // Before what has the focus goes.
        let lost = |widget: &gtk::Button, stays: bool| {
            if !stays && widget.is_focus() {
                self.root.grab_focus();
            }
            widget.set_visible(stays);
        };
        lost(&self.save, missing.is_none());
        let offer = missing.and_then(|(_, offer)| offer);
        lost(&self.offer, offer.is_some());
        if let Some(offer) = offer {
            self.offer.set_label(offer.label());
        }
        if let FileState::Ready(media) = open.viewer.state() {
            let made_from = media.bytes.as_ptr();
            let is_shown = |(_, shown): &(Shown, *const u8)| *shown == made_from;
            if !open.shown.borrow().as_ref().is_some_and(is_shown) {
                self.clear();
                open.size.take();
                let shown = if is_video {
                    self.video(&open, media)
                } else {
                    self.picture(&open, media)
                };
                open.shown.replace(Some((shown, made_from)));
            }
        } else {
            open.shown.take();
            open.size.take();
            self.clear();
        }
        let is_seen = open.size.get().is_some();
        let says = missing.map(|(says, _)| says);
        let says = says.or_else(|| (is_video && !is_seen).then_some("Loading video…"));
        self.says.set_text(says.unwrap_or_default());
        self.status.set_visible(says.is_some());
        self.place.set_visible(says.is_none());
        if let Some((width, height)) = open.size.get() {
            let plan = if is_whole {
                Plan::Filling(width, height)
            } else {
                Plan::Within(width, height)
            };
            self.plan.set_plan(plan, self.context.scale());
        }
        if let Some(shown) = self.place.first_child() {
            shown.set_visible(is_seen);
        }
    }

    fn picture(self: &Rc<Self>, open: &Rc<Open>, media: Media) -> Shown {
        let picture = Picture::new(gtk::ContentFit::Contain);
        self.put(&picture.root);
        picture.show(media, self.room(), self.sized(open));
        Shown::Picture(picture)
    }

    fn video(self: &Rc<Self>, open: &Rc<Open>, media: Media) -> Shown {
        let sized = self.sized(open);
        let (this, of) = (Rc::downgrade(self), Rc::downgrade(open));
        let work = async move {
            let is_ready = snowdrop_player::ready().await;
            let Some((this, open)) = this.upgrade().zip(of.upgrade()) else {
                return;
            };
            let theatre = is_ready.and_then(|()| {
                let runtime = &this.context.app.app().runtime;
                Theatre::new(runtime, &media, this.context.sound, sized.clone())
            });
            match theatre {
                Ok(theatre) => {
                    this.put(theatre.root());
                    let viewer = Rc::downgrade(&this);
                    theatre.on_whole(move |on| {
                        if let Some(viewer) = viewer.upgrade() {
                            viewer.set_whole(on);
                        }
                    });
                    let made_from = media.bytes.as_ptr();
                    open.shown.replace(Some((Shown::Video(theatre), made_from)));
                }
                Err(error) => {
                    log::error!("{error}");
                    sized(None);
                }
            }
        };
        Shown::Soon(Soon(glib::spawn_future_local(work)))
    }

    fn put(&self, shown: &impl IsA<gtk::Widget>) {
        shown.add_css_class("viewer-picture");
        shown.set_visible(false);
        self.place.append(shown);
    }

    /// Hears how large what was put there is, or that it can't be shown.
    fn sized(self: &Rc<Self>, open: &Rc<Open>) -> impl Fn(Option<Size>) + Clone + 'static {
        let (this, open) = (Rc::downgrade(self), Rc::downgrade(open));
        move |size| {
            let Some((this, open)) = this.upgrade().zip(open.upgrade()) else {
                return;
            };
            if size.is_some() {
                open.size.set(size);
                this.draw();
            } else {
                // What failed goes, so that a new try makes another.
                open.shown.take();
                this.leave_whole();
                open.viewer.is_unreadable();
                this.draw();
            }
        }
    }

    /// No picture has to be larger than the screens are.
    fn room(&self) -> Room {
        let monitors = self.root.display().monitors();
        let monitors = monitors.iter::<gdk::Monitor>().flatten();
        let sides = monitors.map(|monitor| {
            let (place, scale) = (monitor.geometry(), monitor.scale_factor());
            (place.width() * scale, place.height() * scale)
        });
        let (width, height) = sides.fold((0, 0), |most, side| {
            (most.0.max(side.0), most.1.max(side.1))
        });
        match (u32::try_from(width), u32::try_from(height)) {
            (Ok(width @ 1..), Ok(height @ 1..)) => Room::Within(width, height),
            _ => Room::Any,
        }
    }

    fn go(self: &Rc<Self>, on: bool) {
        let Some(open) = self.open.borrow().clone() else {
            return;
        };
        self.leave_whole();
        if on {
            open.viewer.next();
        } else {
            open.viewer.previous();
        }
        self.draw();
        (open.went)(open.viewer.left());
    }

    fn listen(self: &Rc<Self>, close: &gtk::Button) {
        let with = |act: fn(&Rc<Self>)| {
            let this = Rc::downgrade(self);
            move |_: &gtk::Button| {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            }
        };
        close.connect_clicked(with(|this| this.close()));
        self.save.connect_clicked(with(|this| this.save()));
        self.offer.connect_clicked(with(|this| {
            let open = this.open.borrow().clone();
            if let Some(open) = open {
                open.viewer.accept();
            }
        }));
        let [previous, next] = &self.around;
        previous.connect_clicked(with(|this| this.go(false)));
        next.connect_clicked(with(|this| this.go(true)));

        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(this) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::Escape if this.whole.borrow().is_some() => this.set_whole(false),
                gdk::Key::Escape => this.close(),
                gdk::Key::Left | gdk::Key::KP_Left => this.go(false),
                gdk::Key::Right | gdk::Key::KP_Right => this.go(true),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);

        let click = gtk::GestureClick::new();
        let this = Rc::downgrade(self);
        click.connect_released(move |_, _, x, y| {
            let Some(this) = this.upgrade() else { return };
            let on = this.root.pick(x, y, gtk::PickFlags::DEFAULT);
            let beside = on.is_some_and(|on| on == this.stage || on == this.place);
            if beside && !this.behind.is_stray() {
                this.close();
            }
        });
        self.root.add_controller(click);
    }

    fn save(&self) {
        let Some(open) = self.open.borrow().clone() else {
            return;
        };
        if let FileState::Ready(media) = open.viewer.state() {
            downloads::keep(&self.context, open.viewer.file_name(), media);
        }
    }
}
