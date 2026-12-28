//! Icons: line drawings in the colour of the text around them. Their size is the stylesheet's.

mod lucide;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{graphene, gsk};

macro_rules! icons {
    ($($(#[$note:meta])* $name:ident = $shape:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Shape {
            $($(#[$note])* $name),*
        }

        impl Shape {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$name),*];

            fn path(self) -> &'static str {
                match self {
                    $(Self::$name => lucide::$shape),*
                }
            }
        }
    };
}

icons! {
    Accessibility = ACCESSIBILITY,
    AppWindow = APP_WINDOW,
    Archive = ARCHIVE,
    ArchiveRestore = ARCHIVE_RESTORE,
    ArrowDown = ARROW_DOWN,
    ArrowLeft = ARROW_LEFT,
    ArrowUp = ARROW_UP,
    AtSign = AT_SIGN,
    AudioLines = AUDIO_LINES,
    BadgeCheck = BADGE_CHECK,
    Ban = BAN,
    Bell = BELL,
    BellOff = BELL_OFF,
    BellRing = BELL_RING,
    Braces = BRACES,
    ChartBar = CHART_BAR,
    Check = CHECK,
    CheckCheck = CHECK_CHECK,
    ChevronDown = CHEVRON_DOWN,
    ChevronLeft = CHEVRON_LEFT,
    ChevronRight = CHEVRON_RIGHT,
    ChevronsDownUp = CHEVRONS_DOWN_UP,
    ChevronsUpDown = CHEVRONS_UP_DOWN,
    CircleAlert = CIRCLE_ALERT,
    CircleCheck = CIRCLE_CHECK,
    CircleSlash = CIRCLE_SLASH,
    CircleStop = CIRCLE_STOP,
    CircleX = CIRCLE_X,
    ClipboardCopy = CLIPBOARD_COPY,
    Clock = CLOCK,
    CloudDownload = CLOUD_DOWNLOAD,
    Copy = COPY,
    Download = DOWNLOAD,
    Ellipsis = ELLIPSIS,
    EllipsisVertical = ELLIPSIS_VERTICAL,
    ExternalLink = EXTERNAL_LINK,
    Eye = EYE,
    FileCode = FILE_CODE,
    FileText = FILE_TEXT,
    FileUp = FILE_UP,
    Film = FILM,
    FolderInput = FOLDER_INPUT,
    FolderMinus = FOLDER_MINUS,
    FolderOpen = FOLDER_OPEN,
    FolderPlus = FOLDER_PLUS,
    Forward = FORWARD,
    HardDrive = HARD_DRIVE,
    Hash = HASH,
    IdCard = ID_CARD,
    Image = IMAGE,
    ImageDown = IMAGE_DOWN,
    ImageOff = IMAGE_OFF,
    ImagePlus = IMAGE_PLUS,
    Images = IMAGES,
    Inbox = INBOX,
    Info = INFO,
    Key = KEY_ROUND,
    KeyRound = KEY_ROUND,
    Keyboard = KEYBOARD,
    Link = LINK,
    Link2 = LINK_2,
    Links = LINK_2,
    ListPlus = LIST_PLUS,
    Loader = LOADER_CIRCLE,
    LockKeyhole = LOCK_KEYHOLE,
    LogOut = LOG_OUT,
    Maximize = MAXIMIZE,
    Megaphone = MEGAPHONE,
    Menu = MENU,
    MessageSquare = MESSAGE_SQUARE,
    MessageSquareDot = MESSAGE_SQUARE_DOT,
    MessageSquareText = MESSAGE_SQUARE_TEXT,
    Mic = MIC,
    Minimize = MINIMIZE,
    Music = MUSIC,
    Paintbrush = PAINTBRUSH,
    Palette = PALETTE,
    Pause = PAUSE,
    PenLine = PEN_LINE,
    Pencil = PENCIL,
    Phone = PHONE,
    Pin = PIN,
    PinOff = PIN_OFF,
    Play = PLAY,
    PlugZap = PLUG_ZAP,
    Plus = PLUS,
    Puzzle = PUZZLE,
    QrCode = QR_CODE,
    RefreshCw = REFRESH_CW,
    Reply = REPLY,
    RotateCcw = ROTATE_CCW,
    RotateCw = ROTATE_CW,
    Rows = ROWS_3,
    Save = SAVE,
    Search = SEARCH,
    SearchX = SEARCH_X,
    Send = SEND,
    Settings = SETTINGS,
    Settings2 = SETTINGS_2,
    Shield = SHIELD,
    ShieldAlert = SHIELD_ALERT,
    ShieldCheck = SHIELD_CHECK,
    ShieldOff = SHIELD_OFF,
    Sigma = SIGMA,
    Slash = SLASH,
    SlidersHorizontal = SLIDERS_HORIZONTAL,
    Smartphone = SMARTPHONE,
    Smile = SMILE,
    SmilePlus = SMILE_PLUS,
    Sparkles = SPARKLES,
    SquarePen = SQUARE_PEN,
    SquareTerminal = SQUARE_TERMINAL,
    Star = STAR,
    Sticker = STICKER,
    Timer = TIMER,
    Trash = TRASH_2,
    TriangleAlert = TRIANGLE_ALERT,
    Upload = UPLOAD,
    UserMinus = USER_MINUS,
    UserPlus = USER_PLUS,
    UserRound = USER_ROUND,
    Users = USERS,
    UsersRound = USERS_ROUND,
    Video = VIDEO,
    Volume = VOLUME_2,
    VolumeOff = VOLUME_X,
    WifiOff = WIFI_OFF,
    X = X,
}

/// The square the shapes are drawn in.
const BOX: f32 = 24.0;
const LINE: f32 = 2.0;

glib::wrapper! {
    pub struct Icon(ObjectSubclass<imp::Icon>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Icon {
    /// `size` in px, one of the `icon-` classes of the look.
    pub fn new(shape: Shape, size: u8) -> Self {
        let icon: Self = glib::Object::builder()
            // It says nothing the text or the button's name does not.
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("halign", gtk::Align::Center)
            .property("valign", gtk::Align::Center)
            .build();
        // Without its rule it would have no size, and not be seen.
        debug_assert!(
            include_str!("../style/base.css").contains(&format!("\n.icon-{size} {{")),
            "the look has no icon-{size}"
        );
        icon.add_css_class(&format!("icon-{size}"));
        icon.set_shape(shape);
        icon
    }

    /// Its lines are this wide, not 2, on the 24 it is drawn on.
    pub fn with_lines(self, wide: f32) -> Self {
        self.imp().line.set(wide);
        self
    }

    /// What its lines go around is coloured in too.
    pub fn filled(self) -> Self {
        self.imp().filled.set(true);
        self
    }

    pub fn set_shape(&self, shape: Shape) {
        // The shapes are constants, and a test reads every one.
        self.imp().path.replace(gsk::Path::parse(shape.path()).ok());
        self.queue_draw();
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, gsk};

    use super::{BOX, LINE, fit};

    #[derive(Debug)]
    pub struct Icon {
        pub(super) path: RefCell<Option<gsk::Path>>,
        pub(super) line: Cell<f32>,
        pub(super) filled: Cell<bool>,
    }

    impl Default for Icon {
        fn default() -> Self {
            Self {
                path: RefCell::default(),
                line: Cell::new(LINE),
                filled: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Icon {
        const NAME: &'static str = "SnowdropIcon";
        type Type = super::Icon;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("icon");
        }
    }

    impl ObjectImpl for Icon {}

    impl WidgetImpl for Icon {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            if let Some(path) = &*self.path.borrow() {
                let stroke = gsk::Stroke::new(self.line.get());
                stroke.set_line_cap(gsk::LineCap::Round);
                stroke.set_line_join(gsk::LineJoin::Round);
                fit(snapshot, &*widget, BOX);
                if self.filled.get() {
                    snapshot.append_fill(path, gsk::FillRule::Winding, &widget.color());
                }
                snapshot.append_stroke(path, &stroke, &widget.color());
            }
        }
    }
}

/// Scales what is drawn next so that a square of `side` fills the widget.
fn fit(snapshot: &gtk::Snapshot, widget: &impl IsA<gtk::Widget>, side: f32) {
    #[allow(clippy::cast_precision_loss, reason = "a widget is a few px wide")]
    let (width, height) = (widget.width() as f32, widget.height() as f32);
    let scale = width.min(height) / side;
    snapshot.translate(&graphene::Point::new(
        (width - side * scale) / 2.0,
        (height - side * scale) / 2.0,
    ));
    snapshot.scale(scale, scale);
}

glib::wrapper! {
    /// Snowdrop's own mark: a single nodding snowdrop in the colour of the text around it.
    pub struct Mark(ObjectSubclass<mark::Mark>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Mark {
    /// `size` as for an [`Icon`].
    pub fn new(size: u8) -> Self {
        let mark: Self = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("halign", gtk::Align::Center)
            .property("valign", gtk::Align::Center)
            .build();
        mark.add_css_class(&format!("icon-{size}"));
        mark
    }
}

mod mark {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    use super::fit;

    const STEM: &str = "M21 14C25 7 32 7 33 15";
    /// The petals hang from where the stem ends.
    const FLOWER: (f32, f32) = (33.0, 19.0);
    const CENTRE: &str =
        "M0 1C7 6 9 21 5.5 29.5 4 33 1.5 34.5 0 36-1.5 34.5-4 33-5.5 29.5-9 21-7 6 0 1Z";
    const SIDE: &str = "M1 0C12 0 20 12 21 25 21.4 29.5 18.5 31.5 15.5 30 10 26.5 5 16 1 3Z";
    /// Where the stem meets the flower.
    const CAP: &str = "M-4.25 -0.5a4.25 4.25 0 0 1 8.5 0a4.25 4.25 0 0 1 -8.5 0z";
    /// The gap that keeps two parts apart.
    const GAP: f32 = 2.5;

    #[derive(Debug, Default)]
    pub struct Mark;

    #[glib::object_subclass]
    impl ObjectSubclass for Mark {
        const NAME: &'static str = "SnowdropMark";
        type Type = super::Mark;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("mark");
        }
    }

    impl ObjectImpl for Mark {}

    impl WidgetImpl for Mark {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            // The shapes are constants, and a test draws them.
            let _ = draw(snapshot, &*widget, &widget.color());
        }
    }

    fn draw(
        snapshot: &gtk::Snapshot,
        widget: &impl IsA<gtk::Widget>,
        color: &gdk::RGBA,
    ) -> Result<(), glib::BoolError> {
        let [stem, centre, side, cap] = [STEM, CENTRE, SIDE, CAP].map(gsk::Path::parse);
        let (stem, centre, side, cap) = (stem?, centre?, side?, cap?);
        let filled = |path: &gsk::Path| {
            snapshot.append_fill(path, gsk::FillRule::Winding, color);
        };
        fit(snapshot, widget, 50.0);
        snapshot.translate(&graphene::Point::new(-8.0, -5.0));
        let stroke = gsk::Stroke::new(4.25);
        stroke.set_line_cap(gsk::LineCap::Round);
        snapshot.append_stroke(&stem, &stroke, color);
        snapshot.translate(&graphene::Point::new(FLOWER.0, FLOWER.1));
        without(snapshot, &[&centre, &cap], || {
            filled(&side);
            snapshot.save();
            snapshot.scale(-1.0, 1.0);
            filled(&side);
            snapshot.restore();
        });
        without(snapshot, &[&cap], || filled(&centre));
        filled(&cap);
        Ok(())
    }

    /// Draws with `holes` and a gap around them cut out.
    fn without(snapshot: &gtk::Snapshot, holes: &[&gsk::Path], draw: impl FnOnce()) {
        snapshot.push_mask(gsk::MaskMode::InvertedAlpha);
        for hole in holes {
            snapshot.append_fill(hole, gsk::FillRule::Winding, &gdk::RGBA::BLACK);
            snapshot.append_stroke(hole, &gsk::Stroke::new(GAP), &gdk::RGBA::BLACK);
        }
        snapshot.pop();
        draw();
        snapshot.pop();
    }

    #[test]
    fn its_shapes_can_be_read() {
        for shape in [STEM, CENTRE, SIDE, CAP] {
            assert!(gsk::Path::parse(shape).is_ok(), "{shape}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_can_be_read_and_stays_in_its_box() {
        for shape in Shape::ALL {
            let path = gsk::Path::parse(shape.path()).unwrap_or_else(|_| panic!("{shape:?}"));
            let bounds = path.bounds().expect("it draws something");
            assert!(bounds.x() >= 0.0 && bounds.y() >= 0.0, "{shape:?}");
            assert!(bounds.x() + bounds.width() <= BOX, "{shape:?}");
            assert!(bounds.y() + bounds.height() <= BOX, "{shape:?}");
        }
    }
}
