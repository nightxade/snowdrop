//! Answers a journey's questions about what the app has on screen.
//!
//! For test builds only: whoever can reach the socket can read every message shown. It listens only
//! when `SNOWDROP_INSPECT` names a socket.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc;
use std::thread;

use gtk::prelude::*;
use gtk::{gdk, glib, graphene};
use serde_json::{Value, json};

/// Starts answering, if the environment asks for it.
pub fn start() -> io::Result<()> {
    let Some(path) = std::env::var_os("SNOWDROP_INSPECT") else {
        return Ok(());
    };
    let listener = UnixListener::bind(path)?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // Whoever asked has gone: nothing to tell anyone.
            let _ = serve(stream);
        }
    });
    Ok(())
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
    glib::MainContext::default().spawn_with_priority(glib::Priority::LOW, async move {
        let _ = send.send(answer(&question));
    });
    receive
        .recv()
        .unwrap_or_else(|_| json!({ "error": "the app is closing" }))
}

fn answer(question: &Value) -> Value {
    if let Some(selector) = question["find"].as_str() {
        let mut found = Vec::new();
        for root in roots() {
            collect(&root, &parse(selector), &mut found);
        }
        return json!({ "ok": found });
    }
    if let Some(file) = question["screenshot"].as_str() {
        return match screenshot(file) {
            Ok(()) => json!({ "ok": null }),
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

fn describe(widget: &gtk::Widget) -> Value {
    let (x, y) = place(widget);
    json!({
        "kind": widget.type_().name(),
        "classes": widget.css_classes().iter().map(ToString::to_string).collect::<Vec<_>>(),
        "text": text(widget),
        "x": x,
        "y": y,
        "width": widget.width(),
        "height": widget.height(),
        "focused": widget.is_focus(),
        "enabled": widget.is_sensitive(),
    })
}

fn text(widget: &gtk::Widget) -> Option<String> {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return Some(label.text().into());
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

fn screenshot(file: &str) -> Result<(), String> {
    let window = roots()
        .into_iter()
        .find(WidgetExt::is_mapped)
        .ok_or("no window is open")?;
    let (width, height) = (window.width(), window.height());
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(&window)).snapshot(&snapshot, width.into(), height.into());
    let node = snapshot.to_node().ok_or("the window draws nothing")?;
    let renderer = window
        .native()
        .and_then(|n| n.renderer())
        .ok_or("the window has no renderer")?;
    renderer
        .render_texture(node, None)
        .save_to_png(file)
        .map_err(|error| error.to_string())
}
