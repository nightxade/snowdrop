//! Answers a journey's questions about what the app has on screen.
//!
//! For test builds only: whoever can reach the socket can read every message shown. It listens only
//! when `SNOWDROP_INSPECT` names a socket.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene};
use serde_json::{Value, json};

/// Longer than any frame takes, also on a computer that is busy with other tests.
const FRAME: Duration = Duration::from_secs(3);

/// Longer than the app works at anything by itself.
const WORK: Duration = Duration::from_secs(10);
/// Between two looks at whether it still does.
const SOON: Duration = Duration::from_millis(2);

/// What the program itself does when a journey asks for it, with why it can't.
type Does = Rc<dyn Fn(Value) -> LocalBoxFuture<'static, Result<Value, String>>>;

/// Lets time pass that the program has a clock of its own for.
type Passes = Rc<dyn Fn(Duration) -> LocalBoxFuture<'static, ()>>;

thread_local! {
    static PASSES: RefCell<Option<Passes>> = const { RefCell::new(None) };
    static DOES: RefCell<Option<Does>> = const { RefCell::new(None) };
    static WORKS: RefCell<Option<Works>> = const { RefCell::new(None) };
    static KNOWN: RefCell<Known> = RefCell::default();
}

/// Whether the program is still at something that goes on without anyone.
type Works = Rc<dyn Fn() -> bool>;

/// The widgets a journey was told of, so that it can ask about the same one again. It must not keep
/// them.
#[derive(Default)]
struct Known {
    last: u64,
    /// By where they are in memory, which another one may take over.
    ids: HashMap<usize, (u64, glib::WeakRef<gtk::Widget>)>,
}

impl Known {
    fn id_of(&mut self, widget: &gtk::Widget) -> u64 {
        let place = widget.as_ptr() as usize;
        if let Some((id, known)) = self.ids.get(&place)
            && known.upgrade().is_some()
        {
            return *id;
        }
        self.last += 1;
        self.ids.insert(place, (self.last, widget.downgrade()));
        self.last
    }

    fn widget(&self, id: u64) -> Option<gtk::Widget> {
        let mut known = self.ids.values();
        known.find(|(its, _)| *its == id)?.1.upgrade()
    }
}

/// Has `does` answer to what a journey asks to have happen. For the main thread.
pub fn on_request(
    does: impl Fn(Value) -> LocalBoxFuture<'static, Result<Value, String>> + 'static,
) {
    DOES.set(Some(Rc::new(does)));
}

/// Has `passes` let time pass when a journey waits: the program's clock stands still otherwise.
/// Without it a journey waits by the real one. For the main thread.
pub fn on_pass(passes: impl Fn(Duration) -> LocalBoxFuture<'static, ()> + 'static) {
    PASSES.set(Some(Rc::new(passes)));
}

/// Has every answer wait while `works` says so. For the main thread.
pub fn waits_while(works: impl Fn() -> bool + 'static) {
    WORKS.set(Some(Rc::new(works)));
}

/// Starts answering, if the environment asks for it. Before a window is open: see [`meet_display`].
pub fn start() -> io::Result<()> {
    let Some(path) = std::env::var_os("SNOWDROP_INSPECT") else {
        return Ok(());
    };
    // An earlier start of the program left it.
    if let Err(error) = fs::remove_file(&path)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    let listener = UnixListener::bind(path)?;
    meet_display()?;
    follow_display();
    end_what_never_ends();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // Whoever asked has gone: nothing to tell anyone.
            let _ = serve(stream);
        }
    });
    Ok(())
}

/// Waits until GTK knows how large the display is. Until it hears from it, its web display counts as
/// 1024 × 768, and a window that was opened then never grows beyond that.
fn meet_display() -> io::Result<()> {
    let Some(size) = std::env::var("SNOWDROP_DISPLAY_SIZE").ok() else {
        return Ok(());
    };
    let is_met = || {
        let monitor = gdk::Display::default()?.monitors().item(0)?;
        let its = monitor.downcast::<gdk::Monitor>().ok()?.geometry();
        Some(format!("{}x{}", its.width(), its.height()) == size)
    };
    let context = glib::MainContext::default();
    let end = Instant::now() + WORK;
    while is_met() != Some(true) {
        if Instant::now() > end {
            return Err(io::Error::other(format!("the display is not {size}")));
        }
        if !context.iteration(false) {
            thread::sleep(SOON);
        }
    }
    Ok(())
}

/// The windows follow the size of the display. GTK's web display only makes a note of it: a window
/// takes it over when something else has it laid out again.
fn follow_display() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let monitors = display.monitors();
    for monitor in monitors.iter::<gdk::Monitor>().flatten() {
        monitor.connect_geometry_notify(|_| {
            for window in roots() {
                window.queue_resize();
            }
        });
    }
}

/// An animation without end, as of a spinner, plays once: with one, the window is never at rest, and
/// GTK's web display takes long for each frame of what turns.
fn end_what_never_ends() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let once = gtk::CssProvider::new();
    once.load_from_string("* { animation-iteration-count: 1; }");
    // Above the look of the app, and above what a user adds to it.
    let above = gtk::STYLE_PROVIDER_PRIORITY_USER + 100;
    gtk::style_context_add_provider_for_display(&display, &once, above);
}

fn serve(mut stream: UnixStream) -> io::Result<()> {
    for line in BufReader::new(stream.try_clone()?).lines() {
        let answer = match serde_json::from_str::<Value>(&line?) {
            Ok(question) => on_main_thread(question),
            Err(error) => json!({ "error": error.to_string() }),
        };
        writeln!(stream, "{answer}")?;
    }
    Ok(())
}

/// Widgets can only be read where they live. Asked at low priority, so that the app has first dealt
/// with everything already waiting for it.
fn on_main_thread(question: Value) -> Value {
    let (send, receive) = mpsc::channel();
    glib::MainContext::default().invoke_with_priority(glib::Priority::LOW, move || {
        glib::spawn_future_local(async move {
            let ready = glib::future_with_timeout(WORK, at_rest()).await;
            let _ = send.send(match ready {
                Ok(()) => answer(&question).await,
                Err(_) => json!({ "error": "the app is still working" }),
            });
        });
    });
    receive
        .recv()
        .unwrap_or_else(|_| json!({ "error": "the app is closing" }))
}

/// Waits until the app has had all input from before the question, is done with what it was at, and
/// that is on screen. From then on it only waits for time, for the user or for another program.
async fn at_rest() {
    let works = || WORKS.with_borrow(Clone::clone).is_some_and(|works| works());
    in_place().await;
    loop {
        // What was waiting is dealt with first, which may begin more.
        glib::timeout_future_with_priority(glib::Priority::LOW, Duration::ZERO).await;
        if works() {
            glib::timeout_future(SOON).await;
            continue;
        }
        in_place().await;
        if !works() {
            return;
        }
    }
}

/// Waits until what just changed is laid out, as a widget is not where it says before that, and until
/// the display has said that it has the frame. It says everything in order: what was pressed before
/// this began has then arrived, however slow the computer is.
async fn in_place() {
    for window in roots() {
        let clock = window.frame_clock().filter(|_| window.is_mapped());
        let Some(clock) = clock else { continue };
        let (done, laid_out) = futures_channel::oneshot::channel();
        let done = Cell::new(Some(done));
        let after = clock.connect_after_paint(move |_| {
            if let Some(done) = done.take() {
                let _ = done.send(());
            }
        });
        clock.request_phase(gdk::FrameClockPhase::PAINT);
        // A window that is not on screen has no frames.
        let _ = glib::future_with_timeout(FRAME, laid_out).await;
        clock.disconnect(after);
        let frame = clock.frame_counter();
        while clock.timings(frame).is_some_and(|its| !its.is_complete()) {
            glib::timeout_future(SOON).await;
        }
    }
}

async fn answer(question: &Value) -> Value {
    if let Some(ms) = question["pass"].as_u64() {
        let passes = PASSES.with_borrow(Clone::clone);
        if let Some(passes) = &passes {
            passes(Duration::from_millis(ms)).await;
        }
        return json!({ "ok": passes.is_some() });
    }
    if let Some(what) = question.get("happens") {
        let does = DOES.with_borrow(Clone::clone);
        let Some(does) = does else {
            return json!({ "error": "nothing can happen here" });
        };
        return match does(what.clone()).await {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error }),
        };
    }
    if let Some(selector) = question["find"].as_str() {
        let mut found = Vec::new();
        for root in roots() {
            collect(&root, &parse(selector), &mut found);
        }
        return json!({ "ok": found });
    }
    if question["focus"] == true {
        let focus = roots()
            .into_iter()
            .filter_map(|root| root.downcast::<gtk::Window>().ok())
            .find_map(|window| gtk::prelude::GtkWindowExt::focus(&window));
        return json!({ "ok": focus.map(|widget| describe(&widget)) });
    }
    if question["close"] == true {
        let open = roots().into_iter().filter(WidgetExt::is_mapped);
        let window = open.filter_map(|root| root.downcast::<gtk::Window>().ok());
        window.for_each(|window| window.close());
        return json!({ "ok": null });
    }
    if let Some(file) = question["screenshot"].as_str() {
        return match screenshot(file).await {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error }),
        };
    }
    if let Some(id) = question["target"].as_u64() {
        return json!({ "ok": target(id) });
    }
    if let Some([x, y]) = question["colour"].as_array().map(Vec::as_slice) {
        let place = (x.as_f64().unwrap_or(-1.0), y.as_f64().unwrap_or(-1.0));
        return match colour(place).await {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error }),
        };
    }
    json!({ "error": "unknown question" })
}

fn roots() -> Vec<gtk::Widget> {
    gtk::Window::list_toplevels()
}

/// `.chat .message.mention` as the classes wanted at each level.
fn parse(selector: &str) -> Vec<Vec<&str>> {
    selector
        .split_whitespace()
        .map(|part| part.split('.').filter(|class| !class.is_empty()).collect())
        .collect()
}

/// Adds the widgets in `widget` that match. A level is used up by the first ancestor that fits it.
fn collect(widget: &gtk::Widget, wanted: &[Vec<&str>], found: &mut Vec<Value>) {
    if !widget.is_mapped() {
        return;
    }
    let [level, deeper @ ..] = wanted else { return };
    let matches = level.iter().all(|class| widget.has_css_class(class));
    if matches && deeper.is_empty() {
        found.push(describe(widget));
    }
    let next = if matches && !deeper.is_empty() {
        deeper
    } else {
        wanted
    };
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect(&widget, next, found);
        child = widget.next_sibling();
    }
}

/// The widget as it is now, and what keeps the pointer from it. `null` if it is not on screen.
fn target(id: u64) -> Value {
    let widget = KNOWN.with_borrow(|known| known.widget(id));
    let Some(widget) = widget.filter(WidgetExt::is_mapped) else {
        return Value::Null;
    };
    let around = std::iter::successors(Some(widget.clone()), WidgetExt::parent);
    let is_busy = around.into_iter().any(|one| one.has_css_class("data-busy"));
    let obstacle = if widget.width() == 0 || widget.height() == 0 {
        Some("has no size")
    } else if is_covered(&widget) {
        Some("is under something else")
    } else {
        None
    };
    json!({ "node": describe(&widget), "busy": is_busy, "obstacle": obstacle })
}

/// Whether the pointer meets something else in the middle of it.
fn is_covered(widget: &gtk::Widget) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "a size on a screen")]
    let middle = graphene::Point::new(widget.width() as f32 / 2.0, widget.height() as f32 / 2.0);
    let meets = widget.native().and_then(|native| {
        let at = widget.compute_point(&native, &middle)?;
        native.pick(at.x().into(), at.y().into(), gtk::PickFlags::DEFAULT)
    });
    // What lets the pointer through leaves it to what it is in.
    let mut takes = widget.clone();
    let around = std::iter::successors(Some(widget.clone()), WidgetExt::parent);
    for one in around.filter(|one| !one.can_target()) {
        takes = one.parent().unwrap_or(one);
    }
    // A button has its label on top.
    !meets.is_some_and(|it| it == takes || it.is_ancestor(&takes) || takes.is_ancestor(&it))
}

fn describe(widget: &gtk::Widget) -> Value {
    let (x, y) = place(widget);
    json!({
        "id": KNOWN.with_borrow_mut(|known| known.id_of(widget)),
        "kind": widget.type_().name(),
        "classes": widget.css_classes().iter().map(ToString::to_string).collect::<Vec<_>>(),
        "text": text(widget),
        "x": x,
        "y": y,
        "width": widget.width(),
        "height": widget.height(),
        "focused": widget.is_focus(),
        "enabled": widget.is_sensitive(),
        "cursor": widget.cursor().and_then(|cursor| cursor.name()).map(|name| name.to_string()),
    })
}

fn text(widget: &gtk::Widget) -> Option<String> {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return Some(label.text().into());
    }
    if let Some(button) = widget.downcast_ref::<gtk::Button>() {
        return button.label().map(Into::into);
    }
    if let Some(field) = widget.downcast_ref::<gtk::TextView>() {
        let buffer = field.buffer();
        return Some(
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .into(),
        );
    }
    widget
        .dynamic_cast_ref::<gtk::Editable>()
        .map(|field| field.text().into())
}

/// Where the widget's corner is in the main window's surface, through any popovers it is in.
fn place(widget: &gtk::Widget) -> (f64, f64) {
    let (mut x, mut y) = (0.0, 0.0);
    let mut inside = Some(widget.clone());
    while let Some(widget) = inside.take() {
        let Some(native) = widget.native() else { break };
        let corner = widget
            .compute_point(&native, &graphene::Point::zero())
            .unwrap_or_else(graphene::Point::zero);
        let shadow = native.surface_transform();
        x += f64::from(corner.x()) + shadow.0;
        y += f64::from(corner.y()) + shadow.1;
        if let Some(popup) = native.surface().and_downcast::<gdk::Popup>() {
            x += f64::from(popup.position_x());
            y += f64::from(popup.position_y());
            // The parent surface's own shadow is already in the popup's position.
            if let Some(parent) = native.parent().and_then(|parent| parent.native()) {
                let shadow = parent.surface_transform();
                x -= shadow.0;
                y -= shadow.1;
                inside = Some(parent.upcast());
            }
        }
    }
    (x, y)
}

/// Draws the open popovers over the window, which has them in surfaces of their own. `shadow` is
/// around the window, and not in the picture.
fn popovers(widget: &gtk::Widget, shadow: (f64, f64), snapshot: &gtk::Snapshot) {
    let mut child = widget.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Some(popover) = widget
            .downcast_ref::<gtk::Popover>()
            .filter(|p| p.is_mapped())
        {
            let (x, y) = place(&widget);
            #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
            let at = graphene::Point::new((x - shadow.0) as f32, (y - shadow.1) as f32);
            snapshot.save();
            snapshot.translate(&at);
            let (width, height) = (popover.width().into(), popover.height().into());
            gtk::WidgetPaintable::new(Some(popover)).snapshot(snapshot, width, height);
            snapshot.restore();
        }
        popovers(&widget, shadow, snapshot);
    }
}

async fn screenshot(file: &str) -> Result<(), String> {
    let (texture, _) = drawn().await?;
    texture.save_to_png(file).map_err(|error| error.to_string())
}

/// Red, green and blue of what is drawn at `place`, which is as [`place`] has it.
async fn colour(place: (f64, f64)) -> Result<[u8; 3], String> {
    let (texture, shadow) = drawn().await?;
    let (x, y) = (place.0 - shadow.0, place.1 - shadow.1);
    let (width, height) = (f64::from(texture.width()), f64::from(texture.height()));
    if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
        return Err("that is outside of the window".to_owned());
    }
    let mut pixels = gdk::TextureDownloader::new(&texture);
    pixels.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, row) = pixels.download_bytes();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is inside of the picture"
    )]
    let at = y as usize * row + x as usize * 4;
    match bytes.get(at..at + 3) {
        Some(&[red, green, blue]) => Ok([red, green, blue]),
        _ => Err("the picture ends before that".to_owned()),
    }
}

type Picture = (gdk::Texture, (f64, f64));

/// The picture of the window, once there is one: between a change, as each one in a video, and the
/// next frame GTK has nothing to give.
async fn drawn() -> Result<Picture, String> {
    let end = Instant::now() + WORK;
    loop {
        if let Some(picture) = picture()? {
            return Ok(picture);
        }
        if Instant::now() > end {
            return Err("the window draws nothing".to_owned());
        }
        in_place().await;
    }
}

/// What the window shows, and how far its corner is from that of its surface.
fn picture() -> Result<Option<Picture>, String> {
    let window = roots()
        .into_iter()
        .find(WidgetExt::is_mapped)
        .ok_or("no window is open")?;
    let (width, height) = (window.width(), window.height());
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(&window)).snapshot(&snapshot, width.into(), height.into());
    let native = window.native().ok_or("the window has no surface")?;
    let shadow = native.surface_transform();
    popovers(window.upcast_ref(), shadow, &snapshot);
    let Some(node) = snapshot.to_node() else {
        return Ok(None);
    };
    let renderer = native.renderer().ok_or("the window has no renderer")?;
    Ok(Some((renderer.render_texture(node, None), shadow)))
}
