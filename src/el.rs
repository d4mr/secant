//! `El`: the one element type. Views are plain functions that return one.

use std::rc::Rc;

use crate::image::Bitmap;
use crate::input::{Chord, Cursor, Handled, KeyPress, parse_chord};
use crate::motion::Spring;
use crate::pointer::Pointer;
use crate::drag::{DragSpec, DropSpec, SortSpec};
use std::any::{Any, TypeId};
use crate::paint::{Backdrop, Border, BorderPlace, CornerShape, Fill, Fit, Shadow, Transform};
use crate::store::{Act, Cx, State};
use crate::text::{Cut, TextStyle};
use crate::theme::{Ink, Paint, Theme, Under};

/// A stable identity among siblings: what `.key(..)` and `each(..)` take.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id(pub(crate) String);

impl Id {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! key_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Id {
            fn from(value: $t) -> Self { Id(value.to_string()) }
        }
    )*};
}
key_from!(u8, u16, u32, u64, usize, i32, i64, &str, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    Row,
    Column,
    /// Children are layered on top of each other, each filling the parent
    /// unless it is given an offset or a size.
    Stack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Len {
    Auto,
    Px(f32),
    Fill,
    /// A fraction (0..=1) of the parent's size on that axis.
    Frac(f32),
}

/// A length a view wrote, made safe: NaN and infinities become 0, and
/// negatives become 0 (layout has no negative sizes).
pub(crate) fn clean(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// A position a view wrote: NaN and infinities become 0; negatives stay.
pub(crate) fn clean_signed(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// The rarer layout inputs, kept together so the common builders stay
/// cheap: limits, margins, flex weights, wrap, aspect ratio, pinned edges
/// and paint order.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Layout {
    pub min: [Option<Len>; 2],
    pub max: [Option<Len>; 2],
    /// Left, top, right, bottom. `None` is an automatic margin (it takes the
    /// free space, pushing the box away from that side).
    pub margin: [Option<f32>; 4],
    pub shrink: Option<f32>,
    pub basis: Option<Len>,
    pub wrap: bool,
    pub aspect: Option<f32>,
    /// Pinned edges: left, top, right, bottom. Any pinned edge takes the box
    /// out of the flow.
    pub inset: [Option<f32>; 4],
    pub z: i32,
    /// Laid out from the right, or not whatever it is in.
    pub mirrored: Option<bool>,
    /// Turned around where the layout is mirrored.
    pub turns: bool,
}


/// Where children sit across their box: top to bottom in a row, side to side
/// in a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// Where children sit along their box, when there is room to spare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
}

/// How a menu press answers the host ([`El::menu_press`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuPress {
    /// The down is the UI's; the release answers as any other.
    #[default]
    Taken,
    /// The down is the UI's, the release the host's.
    TakenDown,
    /// Neither: the menu shows and the host sees the press as not taken.
    Through,
}

/// On the root of a memoized view's output ([`Cx::memo`]): whose it is.
#[derive(Clone, Debug)]
pub(crate) struct MemoMark {
    /// The memo's scope path.
    pub path: Rc<str>,
    /// Children supplied by the memo before its caller could append any.
    pub child_count: usize,
    /// The memo was reused: this is its root alone, and the elements below
    /// it are the ones the memo built when it last ran (the runtime keeps
    /// their nodes, or copies them from the memo).
    pub kept: bool,
}

/// What an element is, for accessibility and for agents querying the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Group,
    Button,
    /// Goes somewhere (a page, a settings pane) rather than doing
    /// something: pressed like a button (a click, Enter or Space), read as
    /// a link (AXLink on macOS).
    Link,
    Tab,
    TabList,
    List,
    Image,
    TextField,
    ScrollArea,
    ListItem,
    Switch,
    RadioGroup,
    Radio,
    Separator,
    Checkbox,
    Menu,
    MenuItem,
    Tooltip,
    ProgressBar,
    /// Important, time-sensitive news: read out at once.
    Alert,
    /// Advisory news (a toast, a status line): read out when idle.
    Status,
    Dialog,
    /// A terminal's screen: read-only, multi-line text (AXTextArea) with a
    /// caret. Give it the screen's text with [`El::value`] and the cursor
    /// with [`El::a11y_caret`]; assistive technology reads it line by line
    /// and follows the caret.
    Terminal,
    /// A landmark of links or controls that move around the app or the
    /// page (a browser's back, forward and address controls).
    Navigation,
    /// A row of controls (a browser's top bar).
    Toolbar,
    /// A landmark for searching: the region around a search field.
    Search,
    /// A title of what follows ([`El::heading`] says how deep): a screen
    /// reader's user moves from one to the next.
    Heading,
    /// A value moved between two ends: a volume, a position in a film.
    /// Give it [`El::range`] and [`El::on_adjust`].
    Slider,
}

/// How to change an adjustable element's value ([`El::on_adjust`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Adjust {
    /// A step up: a swipe up in VoiceOver, the Right or Up arrow key.
    Increment,
    /// A step down.
    Decrement,
    /// To this value, inside the element's range.
    To(f64),
}

impl Role {
    /// The name it has in [`Ui::tree_json`](crate::Ui::tree_json).
    pub fn name(self) -> &'static str {
        match self {
            Role::Group => "group",
            Role::Button => "button",
            Role::Link => "link",
            Role::Tab => "tab",
            Role::TabList => "tablist",
            Role::List => "list",
            Role::Image => "image",
            Role::TextField => "textfield",
            Role::ScrollArea => "scrollarea",
            Role::ListItem => "listitem",
            Role::Switch => "switch",
            Role::RadioGroup => "radiogroup",
            Role::Radio => "radio",
            Role::Separator => "separator",
            Role::Checkbox => "checkbox",
            Role::Menu => "menu",
            Role::MenuItem => "menuitem",
            Role::Tooltip => "tooltip",
            Role::ProgressBar => "progressbar",
            Role::Alert => "alert",
            Role::Status => "status",
            Role::Dialog => "dialog",
            Role::Terminal => "terminal",
            Role::Navigation => "navigation",
            Role::Toolbar => "toolbar",
            Role::Search => "search",
            Role::Heading => "heading",
            Role::Slider => "slider",
        }
    }
}

pub(crate) type PressHandler = Rc<dyn Fn(&mut Act)>;
pub(crate) type AdjustHandler = Rc<dyn Fn(&mut Act, Adjust)>;
pub(crate) type HoverHandler = Rc<dyn Fn(&mut Act, bool)>;
pub(crate) type KeyHandler = Rc<dyn Fn(&mut Act, KeyPress) -> Handled>;
pub(crate) type Restyle = Rc<dyn Fn(El) -> El>;

/// Everything about how an element is painted, apart from its text: the
/// part `.hover(..)`, `.pressed(..)` and `.focused(..)` can change, and the
/// part `.animate(..)` moves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    pub fill: Fill,
    pub radii: [f32; 4],
    pub corner: CornerShape,
    pub border: Option<Border>,
    pub border_place: BorderPlace,
    pub shadows: Vec<Shadow>,
    pub backdrop: Option<Backdrop>,
    pub grain: f32,
    pub opacity: f32,
    pub mask: Option<crate::paint::OpacityMask>,
    pub transform: Transform,
    /// Text and field ink.
    pub ink: Paint,
    /// Text only: how a line too long for its room fades, `[width, inset]`
    /// (see [`El::fade_end_inset`]). In the look so a state can move it.
    pub fade: Option<[f32; 2]>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fill: Fill::CLEAR,
            radii: [0.0; 4],
            corner: CornerShape::Round,
            border: None,
            border_place: BorderPlace::Inside,
            shadows: Vec::new(),
            backdrop: None,
            grain: 0.0,
            opacity: 1.0,
            mask: None,
            transform: Transform::IDENTITY,
            ink: Paint::Ink(Ink::Primary),
            fade: None,
        }
    }
}

/// Restyles applied while the element is hovered, focused or pressed.
#[derive(Clone, Default)]
pub(crate) struct States {
    pub hover: Option<Restyle>,
    pub focused: Option<Restyle>,
    pub pressed: Option<Restyle>,
}

/// What an image element shows.
#[derive(Clone)]
pub(crate) enum Source {
    Bitmap(Bitmap),
    Texture(crate::image::ExternalTexture),
}

impl Source {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Source::Bitmap(b) => (b.width(), b.height()),
            Source::Texture(t) => (t.width(), t.height()),
        }
    }
}

/// What makes an element an image.
#[derive(Clone)]
pub(crate) struct PictureSpec {
    pub source: Source,
    pub fit: Fit,
}

#[derive(Clone)]
pub(crate) struct Shortcut {
    /// What the view wrote, for diagnostics and the tree.
    pub spec: String,
    pub chord: Result<Chord, String>,
    pub handler: PressHandler,
    /// `shortcut_through`: runs, and `ui.input(..)` answers `Handled::No`.
    pub through: bool,
}

/// What makes an element a text field.
#[derive(Clone)]
pub(crate) struct FieldSpec {
    /// The `State<String>` holding the value.
    pub value: u64,
    pub placeholder: String,
    pub placeholder_ink: Paint,
    pub multiline: bool,
    pub style: TextStyle,
    pub on_submit: Option<PressHandler>,
    /// Told the whole new text after every edit that changes it.
    pub on_edit: Option<Rc<dyn Fn(&mut Act, &str)>>,
    pub spans: Option<crate::field::spans::SpansOf>,
    pub completion: Option<Completion>,
    pub options: FieldOptions,
}

/// What the arrow key past a field's end puts in it ([`El::completes_to`]).
#[derive(Clone)]
pub(crate) struct Completion {
    pub text: String,
    pub over_selection: bool,
}

/// How a field behaves besides its text and style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldOptions {
    /// Shows a bullet per character; copying and cutting do nothing.
    pub secure: bool,
    /// Selectable and copyable, but nothing edits it.
    pub read_only: bool,
    /// A press that focuses it selects all of it.
    pub select_on_focus: bool,
    /// Multiline height bounds in lines: at least `.0`, at most `.1` (0 for
    /// no limit).
    pub lines: (u32, u32),
    /// `None`: a multiline field does.
    pub spell_check: Option<bool>,
    /// What a software keyboard is told.
    pub traits: crate::device::TextTraits,
}

impl Default for FieldOptions {
    fn default() -> Self {
        FieldOptions { secure: false, read_only: false, select_on_focus: false, lines: (1, 0), spell_check: None, traits: Default::default() }
    }
}

/// One element of the screen: a box, some words, a picture or a field.
///
/// Make one with [`el()`], [`row()`], [`column()`], [`stack()`], [`text()`] and
/// friends, then say what it is like with the methods below. Each one returns
/// the element, so they chain.
#[derive(Clone)]
pub struct El {
    pub(crate) key: Option<Id>,
    pub(crate) dir: Dir,
    pub(crate) width: Len,
    pub(crate) height: Len,
    pub(crate) grow: f32,
    pub(crate) padding: [f32; 4],
    pub(crate) gap: f32,
    pub(crate) align: Align,
    pub(crate) justify: Justify,
    pub(crate) offset: Option<(f32, f32)>,
    pub(crate) layout: Layout,
    pub(crate) look: Look,
    pub(crate) states: States,
    pub(crate) cut: bool,
    /// Override the backdrop lightness band (`lo..=hi` in Oklab L) that this
    /// subtree solves its inks against, without painting a fill.
    pub(crate) ink_band: Option<(f32, f32)>,
    pub(crate) line: crate::text::LineStyle,
    pub(crate) disabled: bool,
    pub(crate) held: bool,
    pub(crate) selected: Option<bool>,
    pub(crate) expanded: Option<bool>,
    pub(crate) focus_ring: bool,
    /// The theme its subtree paints in (`.theme(..)`); None: its parent's.
    pub(crate) theme: Option<std::rc::Rc<Theme>>,
    pub(crate) picture: Option<PictureSpec>,
    pub(crate) vector: Option<crate::vector::Icon>,
    pub(crate) role: Option<Role>,
    pub(crate) label: Option<String>,
    /// What assistive technology reads besides the role and label.
    pub(crate) a11y: Option<Box<crate::a11y::Extra>>,
    pub(crate) on_press: Option<PressHandler>,
    /// `on_press_through`: pressing runs the handler without claiming the
    /// input for the UI.
    pub(crate) press_through: bool,
    /// How a menu press here answers the host (`menu_press`).
    pub(crate) menu_press: MenuPress,
    /// `on_press_down`: acts as the primary button goes down and keeps the
    /// press from going further.
    pub(crate) on_press_down: Option<PressHandler>,
    /// `focus_on_press`: a press focuses it, but Tab passes it by.
    pub(crate) off_walk: bool,
    pub(crate) press_keeps_focus: bool,
    /// `keeps_focus_inside`: focus of an element that leaves goes to a
    /// neighbour in here.
    pub(crate) keeps_focus_inside: bool,
    /// `page_keys`: the key of the scroll area the page keys move.
    pub(crate) page_keys: Option<Box<str>>,
    /// `window_drag`: a press here moves the window.
    pub(crate) window_drag: bool,
    /// `drag_lane::<T>(reach)`: drags of a `T` begun inside stay in it
    /// across.
    pub(crate) lane: Option<crate::drag::LaneSpec>,
    /// `ghost_lands_here`: a landing drag ghost springs onto this.
    pub(crate) lands: bool,
    pub(crate) on_hover: Option<HoverHandler>,
    pub(crate) pointer: crate::pointer::PointerSpec,
    pub(crate) spring: Option<Spring>,
    /// The spring of what does not move, where it has one of its own.
    pub(crate) paint_spring: Option<Spring>,
    /// What live values and fingers do to it.
    pub(crate) bound: Option<Box<crate::live::Bound>>,
    /// The spring moves only the look; the box lands where layout puts it.
    pub(crate) look_only: bool,
    pub(crate) cycle: Option<(crate::motion::Cycle, f64)>,
    pub(crate) layer: Option<crate::layer::Place>,
    pub(crate) modal: bool,
    pub(crate) tooltip: Option<Rc<dyn Fn() -> El>>,
    pub(crate) enter: Option<Restyle>,
    pub(crate) exit: Option<Restyle>,
    pub(crate) shared: Option<Id>,
    pub(crate) text: Option<TextSpec>,
    pub(crate) clip: bool,
    pub(crate) scroll: bool,
    pub(crate) scroll_indicator: Option<Box<(String, crate::ScrollEdge)>>,
    pub(crate) focusable: bool,
    pub(crate) focus_scope: bool,
    pub(crate) on_key: Option<KeyHandler>,
    pub(crate) on_key_up: Option<KeyHandler>,
    pub(crate) shortcuts: Vec<Shortcut>,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) native_cursor: bool,
    pub(crate) field: Option<FieldSpec>,
    /// The scope path of the view that returned this element, set by
    /// `cx.scope(..)`; descendants inherit it.
    pub(crate) scope: Option<Rc<str>>,
    /// Builder calls that do not apply to this kind of element.
    pub(crate) misuse: Vec<String>,
    /// The handle handlers reach this element by (`.target(..)`).
    pub(crate) target: Option<u64>,
    /// Set on a memoized view's root.
    pub(crate) memo: Option<MemoMark>,
    pub(crate) children: Vec<El>,
}

#[derive(Clone, Debug)]
pub(crate) struct TextSpec {
    pub content: String,
    pub style: TextStyle,
    pub rich: Option<Rich>,
}

/// A rich text's spans, and the part of them shaping sees.
#[derive(Clone, Debug)]
pub(crate) struct Rich {
    pub spans: Rc<[crate::text::Span]>,
    pub shape: Rc<[crate::text::ShapeSpan]>,
}

fn new(dir: Dir) -> El {
    El {
        key: None,
        dir,
        width: Len::Auto,
        height: Len::Auto,
        grow: 0.0,
        padding: [0.0; 4],
        gap: 0.0,
        align: Align::Stretch,
        justify: Justify::Start,
        offset: None,
        layout: Layout { margin: [Some(0.0); 4], ..Layout::default() },
        look: Look::default(),
        states: States::default(),
        cut: false,
        ink_band: None,
        line: crate::text::LineStyle::Single,
        disabled: false,
        held: false,
        selected: None,
        expanded: None,
        focus_ring: true,
        theme: None,
        picture: None,
        vector: None,
        role: None,
        label: None,
        a11y: None,
        on_press: None,
        press_through: false,
        menu_press: MenuPress::Taken,
        window_drag: false,
            lane: None,
            lands: false,
        on_hover: None,
        pointer: crate::pointer::PointerSpec::default(),
        spring: None,
        paint_spring: None,
        bound: None,
        look_only: false,
        cycle: None,
        layer: None,
        modal: false,
        tooltip: None,
        enter: None,
        exit: None,
        shared: None,
        text: None,
        clip: false,
        scroll: false,
        scroll_indicator: None,
        focusable: false,
        off_walk: false,
        press_keeps_focus: false,
        keeps_focus_inside: false,
        page_keys: None,
        on_press_down: None,
        focus_scope: false,
        on_key: None,
        on_key_up: None,
        shortcuts: Vec::new(),
        cursor: None,
        native_cursor: false,
        field: None,
        scope: None,
        misuse: Vec::new(),
        target: None,
        memo: None,
        children: Vec::new(),
    }
}

/// A plain box.
pub fn el() -> El {
    new(Dir::Column)
}

/// Children laid out left to right.
pub fn row() -> El {
    new(Dir::Row)
}

/// Children laid out top to bottom.
pub fn column() -> El {
    new(Dir::Column)
}

/// Children layered on top of each other, first child at the back.
pub fn stack() -> El {
    new(Dir::Stack)
}

/// A piece of text in the system font. One line unless `.wrap()` is set.
/// Its color is an ink, solved against the surface it sits on.
pub fn text(content: impl Into<String>) -> El {
    let mut el = new(Dir::Column);
    el.text = Some(TextSpec { content: content.into(), style: TextStyle::default(), rich: None });
    el
}

/// Text whose ranges carry their own ink, weight, slant or background,
/// shaped as one piece (kerning runs across span edges) and drawn as one
/// element: a screen of highlighted code is one element per line, not one
/// per token. Everything a `text(..)` takes applies; spans override the
/// element's ink and weight where they set them.
///
/// ```
/// # use secant::prelude::*;
/// use secant::text::{Font, Span};
/// let line = rich_text("fn main() {}", vec![
///     Span::new(0..2).ink(Ink::Accent).weight(600.0),
///     Span::new(3..7).ink(Paint::rgb8(80, 160, 255)),
/// ])
/// .font(Font::Mono);
/// ```
pub fn rich_text(content: impl Into<String>, spans: impl Into<Vec<crate::text::Span>>) -> El {
    let content = content.into();
    let spans: Rc<[crate::text::Span]> = spans.into().into();
    let shape = crate::text::shape_spans(&content, &spans);
    let mut el = new(Dir::Column);
    el.text = Some(TextSpec { content, style: TextStyle::default(), rich: Some(Rich { spans, shape }) });
    el
}

/// A vector icon, drawn in the element's ink (`.ink(..)`, or the ink it
/// inherits), sharp at any scale. Without a size it is its view box's size;
/// with one side set, the other keeps the view box's aspect ratio. See
/// [`vector`](crate::vector).
///
/// ```
/// # use secant::prelude::*;
/// let check = Icon::from_svg(
///     r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M20 6 9 17l-5-5"/></svg>"#,
/// ).unwrap();
/// let mark = icon(&check).size(16.0, 16.0).ink(Ink::Accent);
/// ```
pub fn icon(icon: &crate::vector::Icon) -> El {
    let mut el = new(Dir::Column);
    el.vector = Some(icon.clone());
    el.role = Some(Role::Image);
    el
}

/// A bitmap, filling its box with [`Fit::Cover`] unless `.fit(..)` says
/// otherwise, clipped to the box's corners. Without a size it takes the
/// bitmap's pixel size in logical pixels. Give it a `.label(..)`: it is
/// what assistive technology reads.
pub fn image(bitmap: &Bitmap) -> El {
    let mut el = new(Dir::Column);
    el.picture = Some(PictureSpec { source: Source::Bitmap(bitmap.clone()), fit: Fit::Cover });
    el.role = Some(Role::Image);
    el
}

/// A texture the host draws (a page frame, a video), filling its box with
/// [`Fit::Cover`] unless `.fit(..)` says otherwise, clipped to the box's
/// corners. Without a size it takes the texture's pixel size in logical
/// pixels. The host supplies the pixels to the renderer each frame; the
/// tree does not rebuild for a new frame of video.
///
/// ```
/// # use secant::prelude::*;
/// let page = ExternalTexture::new(1280, 800).opaque();
/// texture(&page).fill_width().fill_height().radius(10.0);
/// ```
pub fn texture(texture: &crate::image::ExternalTexture) -> El {
    let mut el = new(Dir::Column);
    el.picture = Some(PictureSpec { source: Source::Texture(*texture), fit: Fit::Cover });
    el.role = Some(Role::Image);
    el
}

/// An editable text field showing, and writing to, `value`. One line unless
/// `.multiline()` is set. Focusable, with a text cursor; size and paint it
/// like any box (its padding insets the text).
///
/// ```
/// # use secant::prelude::*;
/// fn search(cx: &mut Cx) -> El {
///     let query = cx.state("query", String::new);
///     field(query).label("Search").placeholder("Search tabs").padding_xy(8.0, 5.0).fill_width()
/// }
/// ```
pub fn field(value: State<String>) -> El {
    let mut el = new(Dir::Column);
    el.field = Some(FieldSpec {
        value: value.id,
        placeholder: String::new(),
        placeholder_ink: Paint::Ink(Ink::Faint),
        multiline: false,
        style: TextStyle::default(),
        on_submit: None,
        on_edit: None,
        spans: None,
        completion: None,
        options: FieldOptions::default(),
    });
    el.focusable = true;
    el.cursor = Some(Cursor::Text);
    el.role = Some(Role::TextField);
    el
}

impl El {
    /// Identity among siblings. `each` sets this for you. The element a
    /// window's view returns has none: it is called `root`, whatever its key.
    pub fn key(mut self, key: impl Into<Id>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Carry `target`: handlers holding the handle focus this element or
    /// scroll to it ([`Target::focus`](crate::Target::focus)). One element
    /// per target; where two carry it, the first in the tree answers.
    pub fn target(mut self, target: crate::Target) -> Self {
        self.target = Some(target.id);
        self
    }

    /// The key this element was given, if any: for a container that keeps
    /// track of its children across builds (which arrived, which left).
    pub fn key_name(&self) -> Option<&str> {
        self.key.as_ref().map(|k| k.0.as_str())
    }

    /// Does a child anywhere below this element have this key? As keys
    /// are local to siblings, this tests presence only, not global identity.
    pub fn has_descendant_key(&self, key: &str) -> bool {
        self.children.iter().any(|child| child.key_name() == Some(key) || child.has_descendant_key(key))
    }

    /// How wide, in points.
    pub fn width(mut self, px: f32) -> Self {
        self.width = Len::Px(clean(px));
        self
    }

    /// How tall, in points.
    pub fn height(mut self, px: f32) -> Self {
        self.height = Len::Px(clean(px));
        self
    }

    /// Width and height, in points.
    pub fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }

    /// Take the parent's full width.
    pub fn fill_width(mut self) -> Self {
        self.width = Len::Fill;
        self
    }

    /// Take the parent's full height.
    pub fn fill_height(mut self) -> Self {
        self.height = Len::Fill;
        self
    }

    /// Take the leftover space along the parent's direction.
    pub fn grow(self) -> Self {
        self.grow_by(1.0)
    }

    /// Take a `weight` share of the leftover space: siblings growing by 1
    /// and 2 split it a third and two thirds. Growing boxes start from
    /// nothing (basis 0) and may shrink below their content, unless
    /// `.basis(..)` or `.shrink(..)` say otherwise.
    pub fn grow_by(mut self, weight: f32) -> Self {
        self.grow = clean(weight);
        self
    }

    /// How much this box gives up when its siblings do not fit, relative to
    /// theirs (0, the default for boxes that do not grow, never shrinks).
    /// A growing box with `.shrink(0.0)` fills the leftover space but is
    /// never smaller than its content.
    pub fn shrink(mut self, weight: f32) -> Self {
        self.layout.shrink = Some(clean(weight));
        self
    }

    /// The size along the parent's direction before growing or shrinking.
    pub fn basis(mut self, px: f32) -> Self {
        self.layout.basis = Some(Len::Px(clean(px)));
        self
    }

    /// A percentage (0..=100) of the parent's width.
    pub fn width_pct(mut self, percent: f32) -> Self {
        self.width = Len::Frac(clean(percent) / 100.0);
        self
    }

    /// A percentage (0..=100) of the parent's height.
    pub fn height_pct(mut self, percent: f32) -> Self {
        self.height = Len::Frac(clean(percent) / 100.0);
        self
    }

    /// Never narrower than this.
    pub fn min_width(mut self, px: f32) -> Self {
        self.layout.min[0] = Some(Len::Px(clean(px)));
        self
    }

    /// Never wider than this.
    pub fn max_width(mut self, px: f32) -> Self {
        self.layout.max[0] = Some(Len::Px(clean(px)));
        self
    }

    /// Never shorter than this.
    pub fn min_height(mut self, px: f32) -> Self {
        self.layout.min[1] = Some(Len::Px(clean(px)));
        self
    }

    /// Never taller than this.
    pub fn max_height(mut self, px: f32) -> Self {
        self.layout.max[1] = Some(Len::Px(clean(px)));
        self
    }

    /// Lay this element and what is in it out from the right (`true`) or
    /// from the left (`false`), whatever the app does. Without it, an app
    /// whose language reads from right to left is mirrored as a whole
    /// ([`Preferences::right_to_left`](crate::Preferences::right_to_left)): rows and
    /// grids start at the right, `Align::Start` and `TextAlign::Start` are
    /// the right edge. What is about places on a surface stays as it is in
    /// every language: the four sides of `padding_sides`, margins and
    /// insets, and rows that scroll or are sorted sideways.
    ///
    /// `.mirrored(false)` is for what does not turn around with the
    /// language: a player's controls, a number pad, a chart.
    pub fn mirrored(mut self, on: bool) -> Self {
        self.layout.mirrored = Some(on);
        self
    }

    /// Turn this around, left for right, where the layout is
    /// [mirrored](El::mirrored): an icon that points along the way one
    /// reads (back, forward, send, undo, a list with bullets).
    pub fn turns(mut self) -> Self {
        self.layout.turns = true;
        self
    }

    /// Width over height. With one side known (a size, a fill, a stretch)
    /// the other follows.
    pub fn aspect(mut self, ratio: f32) -> Self {
        self.layout.aspect = (ratio.is_finite() && ratio > 0.0).then_some(ratio);
        self
    }

    /// Space inside, the same on every side. A text takes up the space but
    /// its words do not move in: pad the box around it instead.
    pub fn padding(mut self, all: f32) -> Self {
        self.padding = [clean(all); 4];
        self
    }

    /// Horizontal then vertical padding.
    pub fn padding_xy(mut self, x: f32, y: f32) -> Self {
        let (x, y) = (clean(x), clean(y));
        self.padding = [x, y, x, y];
        self
    }

    /// Padding per side: left, top, right, bottom.
    pub fn padding_sides(mut self, sides: [f32; 4]) -> Self {
        self.padding = sides.map(clean);
        self
    }

    /// Space outside the box on every side, kept clear of its siblings.
    pub fn margin(mut self, all: f32) -> Self {
        self.layout.margin = [Some(clean_signed(all)); 4];
        self
    }

    /// Horizontal then vertical margin.
    pub fn margin_xy(mut self, x: f32, y: f32) -> Self {
        let (x, y) = (Some(clean_signed(x)), Some(clean_signed(y)));
        self.layout.margin = [x, y, x, y];
        self
    }

    /// Margin per side: left, top, right, bottom. Negative margins overlap
    /// the neighbour.
    pub fn margin_sides(mut self, sides: [f32; 4]) -> Self {
        self.layout.margin = sides.map(|v| Some(clean_signed(v)));
        self
    }

    /// Push the box as far from its left neighbour as the free space allows
    /// (an automatic left margin): `row().child(a).child(b.push_left())`
    /// puts `b` at the far right.
    pub fn push_left(mut self) -> Self {
        self.layout.margin[0] = None;
        self
    }

    /// Push the box as far from its upper neighbour as the free space allows.
    pub fn push_top(mut self) -> Self {
        self.layout.margin[1] = None;
        self
    }

    /// Pin the left edge `px` from the parent's left padding edge. Any
    /// pinned edge takes the box out of the flow (its siblings lay out as if
    /// it were not there) in any parent, not only a `stack`. Pin opposite
    /// edges to stretch between them.
    pub fn left(mut self, px: f32) -> Self {
        self.layout.inset[0] = Some(clean_signed(px));
        self
    }

    /// Pin the top edge `px` below the parent's top. See [`El::left`].
    pub fn top(mut self, px: f32) -> Self {
        self.layout.inset[1] = Some(clean_signed(px));
        self
    }

    /// Pin the right edge `px` in from the parent's right. See [`El::left`].
    pub fn right(mut self, px: f32) -> Self {
        self.layout.inset[2] = Some(clean_signed(px));
        self
    }

    /// Pin the bottom edge `px` up from the parent's bottom. See [`El::left`].
    pub fn bottom(mut self, px: f32) -> Self {
        self.layout.inset[3] = Some(clean_signed(px));
        self
    }

    /// Pin all four edges `px` in from the parent's: an overlay that covers
    /// it.
    pub fn inset(self, px: f32) -> Self {
        self.left(px).top(px).right(px).bottom(px)
    }

    /// Paint (and hit) order among siblings: higher draws above. Siblings
    /// with equal `z` keep their written order. Layout and reading order stay as
    /// written.
    pub fn z(mut self, z: i32) -> Self {
        self.layout.z = z;
        self
    }

    /// Space between children.
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Children's position across the layout direction.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Children's position along the layout direction.
    pub fn justify(mut self, justify: Justify) -> Self {
        self.justify = justify;
        self
    }

    /// Inside a `stack`: place at this offset from the stack's top-left
    /// instead of filling it.
    pub fn offset(mut self, x: f32, y: f32) -> Self {
        self.offset = Some((x, y));
        self
    }

    /// Paint the box. Takes a theme role (`Tok::Raised`), an ink role, a
    /// raw `Oklch` for content colors, or a [`Gradient`](crate::paint::Gradient).
    pub fn fill(mut self, fill: impl Into<Fill>) -> Self {
        self.look.fill = fill.into();
        self
    }

    /// The same radius on every corner.
    pub fn radius(mut self, radius: f32) -> Self {
        self.look.radii = [radius.max(0.0); 4];
        self
    }

    /// Per-corner radii: top-left, top-right, bottom-right, bottom-left.
    pub fn radii(mut self, radii: [f32; 4]) -> Self {
        self.look.radii = radii.map(|r| r.max(0.0));
        self
    }

    /// Continuous-curvature corners. Fills, borders, clips, cuts, shadows
    /// and backdrops all follow the squircle.
    pub fn squircle(mut self) -> Self {
        self.look.corner = CornerShape::Squircle;
        self
    }

    /// A border of `width` logical pixels on every side, inside the box
    /// unless `.border_place(..)` says otherwise. The paint can be a gradient.
    pub fn border(mut self, width: f32, fill: impl Into<Fill>) -> Self {
        let fill = fill.into();
        let place = self.look.border_place;
        self.look.border = Some(Border { widths: [width.max(0.0); 4], hairline: false, place, fill });
        self
    }

    /// A border exactly one device pixel wide, crisp at any scale.
    pub fn hairline(mut self, fill: impl Into<Fill>) -> Self {
        let fill = fill.into();
        let place = self.look.border_place;
        self.look.border = Some(Border { widths: [1.0; 4], hairline: true, place, fill });
        self
    }

    /// A border with its own width per side: top, right, bottom, left. A
    /// side of 0 has no border.
    pub fn border_sides(mut self, widths: [f32; 4], fill: impl Into<Fill>) -> Self {
        let fill = fill.into();
        let place = self.look.border_place;
        self.look.border = Some(Border { widths: widths.map(|w| w.max(0.0)), hairline: false, place, fill });
        self
    }

    /// A one-device-pixel line on the chosen sides only: top, right, bottom,
    /// left. A divider is `.hairline_sides([true, false, false, false], ..)`.
    pub fn hairline_sides(mut self, sides: [bool; 4], fill: impl Into<Fill>) -> Self {
        let fill = fill.into();
        let place = self.look.border_place;
        let widths = sides.map(|on| if on { 1.0 } else { 0.0 });
        self.look.border = Some(Border { widths, hairline: true, place, fill });
        self
    }

    /// Where the border sits: inside the box (the default), centered on its
    /// edge, or outside it.
    pub fn border_place(mut self, place: BorderPlace) -> Self {
        self.look.border_place = place;
        if let Some(border) = &mut self.look.border {
            border.place = place;
        }
        self
    }

    /// Add a drop or inner shadow. Shadows stack in the order given, the
    /// first one lowest.
    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.look.shadows.push(shadow);
        self
    }

    /// Replace all shadows.
    pub fn shadows(mut self, shadows: impl IntoIterator<Item = Shadow>) -> Self {
        self.look.shadows = shadows.into_iter().collect();
        self
    }

    /// Process what is painted behind this box (blur, saturation,
    /// brightness, tint) and show it inside the box's shape, under its fill.
    pub fn backdrop(mut self, backdrop: Backdrop) -> Self {
        self.look.backdrop = Some(backdrop);
        self
    }

    /// Fine film grain over the fill, fixed to the element (it moves with it
    /// and does not swim). Each texel multiplies
    /// the pixel down by up to `amount` of itself, so it only ever darkens
    /// (no white specks) and its depth scales with the surface's lightness.
    /// The same amount reads strongly on a light fill and barely on a near-
    /// black one: light surfaces want ~0.015 to 0.11, dark ones ~0.08 to 0.33
    /// to register the same tooth.
    pub fn grain(mut self, amount: f32) -> Self {
        self.look.grain = amount.clamp(0.0, 1.0);
        self
    }

    /// Fade this subtree into whatever is behind it. This is a paint effect,
    /// independent of clipping, layout, hit testing and accessibility.
    /// For example, `.opacity_mask(OpacityMask::bottom(32.0, 80.0))` leaves
    /// room for a 32 point footer with an 80 point fade above it.
    pub fn opacity_mask(mut self, mask: crate::paint::OpacityMask) -> Self {
        self.look.mask = Some(mask);
        self
    }

    /// The opacity of the element and everything in it, as one group:
    /// overlapping children do not show through each other.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.look.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Move the element and its children after layout.
    /// This is the way to carry something under the pointer: springs inside
    /// it ride along, where a new place in the layout sends each of them
    /// after it.
    pub fn translate(mut self, x: f32, y: f32) -> Self {
        self.look.transform.translate = [x, y];
        self
    }

    /// Scale the element and its children about the origin (the center
    /// unless `.origin(..)` moves it).
    pub fn scale(mut self, scale: f32) -> Self {
        self.look.transform.scale = [scale, scale];
        self
    }

    /// Scale across and down by different amounts, about the [origin](El::origin).
    pub fn scale_xy(mut self, x: f32, y: f32) -> Self {
        self.look.transform.scale = [x, y];
        self
    }

    /// Rotate the element and its children about the origin, clockwise.
    pub fn rotate(mut self, degrees: f32) -> Self {
        self.look.transform.rotate_deg = degrees;
        self
    }

    /// The point scale and rotation happen about, as fractions of the box.
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.look.transform.origin = [x, y];
        self
    }

    /// Restyle while the pointer is over the element (or over the nearest
    /// pressable or focusable element around it, so a label follows its
    /// button). The closure gets the element's look and returns the hovered
    /// one; with `.animate(..)` the change springs.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// el().fill(Tok::Raised).animate(motion::SNAPPY).hover(|s| s.fill(Tok::Accent).scale(1.02));
    /// ```
    pub fn hover(mut self, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.states.hover = Some(Rc::new(restyle));
        self
    }

    /// Scope state restyles to this subtree even inside a larger pressable
    /// surface. For example, a field surround should light up over its own
    /// padding or children, never over the rest of a dialog. Adds no handler
    /// or focus stop.
    pub fn local_states(mut self) -> Self {
        self.pointer.local_states = true;
        self
    }

    /// Compress a control and its contents about the center while pressed,
    /// then spring back. Keeps its hit area and existing transforms, and
    /// leaves only the pressed restyle under Reduce Motion.
    pub fn press_scale(mut self, scale: f32) -> Self {
        self.pointer.press_scale = (scale > 0.0 && scale < 1.0).then_some(scale);
        self
    }

    /// Clear hover in this subtree on the first frame outside it. Layout,
    /// press scale and other animations retain their own springs.
    pub fn instant_hover_exit(mut self) -> Self {
        self.pointer.instant_hover_exit = true;
        self
    }

    /// Restyle while a pointer press on the element (or its nearest
    /// pressable ancestor) is held. Wins over `.hover(..)`.
    pub fn pressed(mut self, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.states.pressed = Some(Rc::new(restyle));
        self
    }

    /// Restyle while focus is on the element or anything inside it (CSS
    /// `:focus-within`).
    pub fn focused(mut self, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.states.focused = Some(Rc::new(restyle));
        self
    }

    /// Image only: how the bitmap fills the box.
    pub fn fit(mut self, fit: Fit) -> Self {
        match &mut self.picture {
            Some(picture) => picture.fit = fit,
            None => self.misuse.push("`.fit(..)` only applies to an `image(..)`.".to_string()),
        }
        self
    }

    /// Draw this box as a decoration line in `style`, its height the
    /// line's thickness and its fill the line's color (a plain fill;
    /// borders, corners and shadows are not drawn). For lines a
    /// [`Span`](crate::text::Span) cannot carry, like a terminal's per-cell
    /// underlines. `Curly` and `Double` reach past the box: a wave a
    /// thickness above and below its middle, a second line two thicknesses
    /// below.
    pub fn line_style(mut self, style: crate::text::LineStyle) -> Self {
        self.line = style;
        self
    }

    /// Punch this box's shape out of everything painted before it, leaving
    /// the target transparent there. In an embedded surface this is a window
    /// through to whatever the host draws underneath. A fill, border and
    /// children are still drawn on top of the hole.
    pub fn cut(mut self) -> Self {
        self.cut = true;
        self
    }

    /// Pin the Oklab lightness band (`lo..=hi`) that this subtree solves its
    /// inks against, overriding the inherited host/parent band without
    /// painting a fill (for example, a space column sliding over a differently
    /// themed frame during a swipe).
    pub fn ink_band(mut self, lo: f32, hi: f32) -> Self {
        let (lo, hi) = (lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0));
        self.ink_band = Some((lo.min(hi), lo.max(hi)));
        self
    }

    /// Not to be seen yet, with all that is in it: laid out, so a host can
    /// ask where it is going to be ([`Ui::held_panes`](crate::Ui::held_panes))
    /// and a field in it can take the keyboard, but not drawn. On the first
    /// frame it is not held it is there at once, without its `.enter(..)`,
    /// which it has waited out, and in that frame's colors: nothing of how it
    /// was built before is left.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    /// Not available: presses, focus and keys pass it by, and the tree
    /// reports it `disabled`. Style it yourself (a faint ink, say).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Whether a disclosure control (a menu button, a notice, a tree row)
    /// is open, for assistive technology and agents.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Focus moved from this element or anything inside it to somewhere
    /// outside it (or nowhere): close a menu when Tab leaves it.
    pub fn on_focus_leave(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.pointer.focus_leave = Some(Rc::new(handler));
        self
    }

    /// Focus came into this element or something inside it (`true`), or
    /// went from inside it to somewhere outside, or nowhere (`false`).
    /// Moves within the element are not changes. Runs after the input that
    /// moved focus, like other handlers; also when the focused element
    /// leaves the tree.
    pub fn on_focus_change(mut self, handler: impl Fn(&mut Act, bool) + 'static) -> Self {
        self.pointer.focus_change = Some(Rc::new(handler));
        self
    }

    /// Take text input while focused, as a field does: typed characters,
    /// dead keys and accents, and every input method's compositions arrive
    /// here as [`TextInput`](crate::TextInput) instead of reaching a field.
    /// Makes the element focusable. Like `.on_key`, runs during
    /// `ui.input(..)`, and its answer goes back to the host. While it has
    /// focus, `ui.text_input_rect()` is `Some` (see `.text_input_rect`).
    pub fn on_text(mut self, handler: impl Fn(&mut Act, crate::TextInput) -> Handled + 'static) -> Self {
        self.pointer.text = Some(Rc::new(handler));
        self.focusable = true;
        self
    }

    /// With `.on_text`: where the caret or composition is, in the element's
    /// own pixels, so the host can put an input method's candidate window
    /// beside it. Without it, the whole element.
    pub fn text_input_rect(mut self, rect: [f32; 4]) -> Self {
        if rect.iter().all(|v| v.is_finite()) {
            self.pointer.text_rect = Some([rect[0], rect[1], rect[2].max(0.0), rect[3].max(0.0)]);
        }
        self
    }

    /// Scroll deltas for an element that scrolls itself (a virtualized
    /// editor or canvas): the wheel or trackpad over it, or over anything
    /// inside it, reaches `handler` first (innermost first, scroll
    /// containers included). `Handled::Yes` keeps the gesture: its later
    /// events come here even if the pointer leaves. `Handled::No` passes it
    /// on to the containers around. Runs during `ui.input(..)`.
    pub fn on_scroll(mut self, handler: impl Fn(&mut Act, crate::ScrollDelta) -> Handled + 'static) -> Self {
        self.pointer.scroll = Some(Rc::new(handler));
        self
    }

    /// The selected or checked state, for assistive technology and agents:
    /// a chosen segment, a switch that is on, the current list row.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Whether the runtime draws its focus ring around this element when it
    /// has focus. Turn it off only when the element shows focus itself, for
    /// example a field inside chrome that glows with `.focused(..)`.
    pub fn focus_ring(mut self, show: bool) -> Self {
        self.focus_ring = show;
        self
    }

    /// What this is, for assistive technology, tests and agents.
    pub fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    /// The accessible name, and the name agents query by.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Extra words read after the name: what a control does, a hint, the
    /// detail line of a row (`aria-description`).
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.a11y.get_or_insert_default().description = Some(description.into());
        self
    }

    /// The current value as words, for a control that is not a field: a
    /// level ("Medium"), a count ("3 of 12"), a progress bar's "40%".
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.a11y.get_or_insert_default().value = Some(value.into());
        self
    }

    /// The current value of a progress bar or slider as a number between
    /// `min` and `max`. Numbers that are not finite are ignored.
    pub fn range(mut self, value: f64, min: f64, max: f64) -> Self {
        if value.is_finite() && min.is_finite() && max.is_finite() {
            self.a11y.get_or_insert_default().range = Some((value, min.min(max), max.max(min)));
        }
        self
    }

    /// A heading, 1 for the title of the whole surface, 2 for its parts,
    /// and so on (at least 1).
    pub fn heading(mut self, level: u8) -> Self {
        self.role = Some(Role::Heading);
        self.a11y.get_or_insert_default().level = Some(level.max(1));
        self
    }

    /// The value can be changed a step at a time: by a swipe up or down in
    /// VoiceOver, and by the arrow keys while this has focus (those an
    /// `on_key` or a shortcut does not take). Without a role this is a
    /// [`Role::Slider`]. Say what it is now with [`El::range`] or
    /// [`El::value`].
    ///
    /// ```
    /// # use secant::prelude::*;
    /// # fn volume(cx: &mut Cx) -> El {
    /// let level = cx.state("level", || 0.5f64);
    /// let now = level.get(cx);
    /// el().size(120.0, 20.0).label("Volume").focusable()
    ///     .range(now, 0.0, 1.0).value(format!("{:.0}%", now * 100.0))
    ///     .on_adjust(move |act, adjust| {
    ///         level.set(act, match adjust {
    ///             Adjust::Increment => (now + 0.1).min(1.0),
    ///             Adjust::Decrement => (now - 0.1).max(0.0),
    ///             Adjust::To(value) => value,
    ///         })
    ///     })
    /// # }
    /// ```
    pub fn on_adjust(mut self, handler: impl Fn(&mut Act, Adjust) + 'static) -> Self {
        self.a11y.get_or_insert_default().adjust = Some(Rc::new(handler));
        self
    }

    /// Something else this can do, by name, for assistive technology: what
    /// a swipe, a hover button or a menu offers to those who can use them
    /// ("Close tab"). VoiceOver lists the actions of the element it is on.
    /// Several calls add several, in order.
    pub fn action(mut self, name: impl Into<String>, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.a11y.get_or_insert_default().actions.push((name.into(), Rc::new(handler)));
        self
    }

    /// Where the caret is in the text given with [`El::value`], as a byte
    /// offset (clamped to it), for [`Role::Terminal`]: assistive technology
    /// follows it.
    pub fn a11y_caret(self, byte: usize) -> Self {
        self.a11y_selection(byte, byte)
    }

    /// What is selected of the text given with [`El::value`], from the byte
    /// it was started at to the one the caret is at.
    pub fn a11y_selection(mut self, anchor: usize, focus: usize) -> Self {
        self.a11y.get_or_insert_default().selection = Some((anchor, focus));
        self
    }

    /// Where the characters of the text given with [`El::value`] stand, for
    /// text the app draws itself: a [`Role::Terminal`], or a
    /// [`Role::TextField`] that takes typing through [`El::on_text`]. A
    /// reader's cursor is drawn there, and what is inside the element is not
    /// read a second time.
    pub fn a11y_cells(mut self, cells: crate::a11y::TextCells) -> Self {
        self.a11y.get_or_insert_default().cells = Some(cells);
        self
    }

    /// A name for tests that find elements on the glass (XCUITest's
    /// `accessibilityIdentifier`, a desktop tree's author id). Nobody hears
    /// it, so it can stay the same when the words change.
    pub fn identifier(mut self, id: impl Into<String>) -> Self {
        self.a11y.get_or_insert_default().identifier = Some(id.into());
        self
    }

    /// What else someone may call this when they speak to it with Voice
    /// Control, the likeliest first: a button labelled "Reload page" answers
    /// to `["Reload", "Refresh"]`. The label counts without being repeated.
    pub fn spoken_as(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.a11y.get_or_insert_default().spoken = names.into_iter().map(Into::into).collect();
        self
    }

    /// The language of this element's own words, as a BCP 47 tag (`"ja"`,
    /// `"pt-BR"`), when it is not the app's: a page's title, a name. A
    /// screen reader takes the voice for it, and shaping the forms of the
    /// characters (a Japanese 直 is not the Chinese one).
    pub fn lang(mut self, tag: impl Into<Rc<str>>) -> Self {
        let tag = tag.into();
        if let Some(text) = &mut self.text {
            text.style.lang = parley::Language::parse(&tag).ok();
        }
        self.a11y.get_or_insert_default().lang = Some(tag);
        self
    }

    /// One of the things a screen reader's user can go through by turning
    /// the rotor to `name` ("Tabs", "Results"), wherever they are on the
    /// screen. Headings and links have rotors of their own already.
    pub fn rotor(mut self, name: impl Into<Rc<str>>) -> Self {
        self.a11y.get_or_insert_default().rotors.push(name.into());
        self
    }

    /// This is a screen of its own inside the surface, called `name`: when
    /// it comes, or is called something else, a screen reader starts at its
    /// first element, and where it was when it comes back to one. A modal is
    /// one without this.
    pub fn screen(mut self, name: impl Into<String>) -> Self {
        self.a11y.get_or_insert_default().screen = Some(name.into());
        self
    }

    /// What VoiceOver's magic tap (two fingers, twice, anywhere) does: the
    /// one thing the screen is for, as playing and pausing. The topmost
    /// element with one answers.
    pub fn on_magic_tap(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.a11y.get_or_insert_default().magic_tap = Some(Rc::new(handler));
        self
    }

    /// For a bar whose text does not grow with the person's text size: at
    /// the largest sizes, a finger that rests on a control in here sees its
    /// name large in the middle of the screen, and lifting presses it
    /// (iOS's large content viewer).
    pub fn large_content(mut self) -> Self {
        self.a11y.get_or_insert_default().large = true;
        self
    }

    /// Nothing for assistive technology: an ornament, or a picture of
    /// something already said in words (`aria-hidden`). Hides everything
    /// inside it too; a focusable element should not be decorative.
    pub fn decorative(mut self) -> Self {
        self.a11y.get_or_insert_default().decorative = true;
        self
    }

    /// While the primary pointer stays over this pressable element, replace
    /// the ordinary release press with a single hold action after the delay.
    pub fn on_hold(mut self, seconds: f64, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.pointer.hold = Some((seconds.max(0.0), Rc::new(move |act, _| handler(act))));
        self
    }

    /// Open a press menu on a hold or a downward pull, whichever comes first.
    /// Both report the original down, even if the pointer has left the button.
    pub fn on_hold_or_pull_down(mut self, seconds: f64, distance: f32, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.hold = Some((seconds.max(0.0), Rc::new(handler)));
        self.pointer.pull_down = Some(distance.max(1.0));
        self
    }

    /// Hear a click, a tap, or Enter and Space while focused. The press has to
    /// end on the element it began on.
    pub fn on_press(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self.press_through = false;
        self
    }

    /// Act as the primary button goes down on this element (not with
    /// Control, which asks for a menu), and keep that press here: nothing
    /// around it hears it go down, is pressed, clicked or focused by it,
    /// and `ui.input(..)` answers the down `Handled::Yes` and its release
    /// `Handled::No`. A small control inside a row that selects on the down
    /// (a tab's close button). Keyboard activation is `on_press`'s.
    pub fn on_press_down(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press_down = Some(Rc::new(handler));
        self
    }

    /// A press on this element's bare area (not on anything inside it that
    /// takes the pointer) moves the window, as a title bar does; a double
    /// click zooms it. Only declared areas move a window: a press anywhere
    /// else, handled or not, never does. Hosts ask
    /// [`Ui::window_drag_at`](crate::Ui::window_drag_at).
    ///
    /// On a single-line [`field`](crate::field()) the bare area is what lies
    /// past its text, and only while it has the focus: for a launcher or a
    /// palette whose field is all there is to hold it by. Its text still
    /// takes the caret and selects, and a press focuses it as ever.
    pub fn window_drag(mut self) -> Self {
        self.window_drag = true;
        self
    }

    /// [`El::on_press`] that does not claim the input: the handler runs,
    /// but `ui.input(..)` answers `Handled::No` for pointer input on this
    /// element (and on what inside it has no press of its own), so an
    /// embedding host also acts on it. For rows in an overlay whose host
    /// selects them too.
    pub fn on_press_through(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self.press_through = true;
        self
    }

    /// Called with `true` when the pointer enters this element or anything
    /// inside it, and `false` when it leaves all of them, also when this
    /// element is taken away under a still pointer. Hover-tracking
    /// elements nested inside each other are all hovered at once.
    pub fn on_hover(mut self, handler: impl Fn(&mut Act, bool) + 'static) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }

    /// Any button goes down on this element or inside it. Bubbles from the
    /// element under the pointer outward; `act.stop()` ends that.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// el().on_pointer_down(|act, p| {
    ///     if p.button == Button::Middle {
    ///         act.stop();
    ///     }
    /// });
    /// ```
    pub fn on_pointer_down(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.down = Some(Rc::new(handler));
        self
    }

    /// Any button comes up over this element or inside it. Bubbles.
    pub fn on_pointer_up(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.up = Some(Rc::new(handler));
        self
    }

    /// A button went down and came up inside this element (any button; see
    /// `p.button`, `p.clicks` and `p.modifiers`). Bubbles. `.on_press(..)`
    /// is the simple form: primary button, innermost pressable only.
    pub fn on_click(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.click = Some(Rc::new(handler));
        self
    }

    /// The pointer moved over this element or inside it, or anywhere while
    /// this element holds the pointer (`.capture()`). Bubbles.
    pub fn on_pointer_move(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.moved = Some(Rc::new(handler));
        self
    }

    /// The secondary button went down here (or the primary with Control,
    /// as on macOS): show a menu. The press does not also press. Bubbles.
    pub fn on_context_menu(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.context = Some(Rc::new(handler));
        self
    }

    /// How a menu press (secondary, or Control-primary) on this element's
    /// menu answers the host: the menu shows either way. `Taken` (the
    /// default) claims the down; `TakenDown` claims the down and leaves
    /// the release; `Through` leaves both, for a host that also sees the
    /// press. The nearest element with an `on_context_menu` decides.
    pub fn menu_press(mut self, answer: MenuPress) -> Self {
        self.menu_press = answer;
        self
    }

    /// A press that started on this element (or inside it) ended, wherever
    /// the pointer is now: a drag released outside, a slider let go.
    pub fn on_release(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.pointer.release = Some(Rc::new(handler));
        self
    }

    /// A press landed anywhere outside this element: close a popover.
    pub fn on_press_outside(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.pointer.outside = Some(Rc::new(handler));
        self
    }

    /// Hold the pointer from a press here until release: moves and the
    /// release go to this element (its `.on_pointer_move` and
    /// `.on_pointer_up`) wherever the pointer goes, and nothing else hovers.
    pub fn capture(mut self) -> Self {
        self.pointer.capture = true;
        self
    }

    /// Let the pointer through this element and everything inside it: they
    /// are never hit, hovered or pressed, and do not hide what is below.
    pub fn pass_through(mut self) -> Self {
        self.pointer.pass_through = true;
        self
    }

    /// Name this element as a hover group for `.group_hover(..)` inside it.
    pub fn group(mut self, name: &str) -> Self {
        self.pointer.group = Some(name.into());
        self
    }

    /// Restyle while the enclosing `.group(name)` element is hovered,
    /// wherever in it the pointer is: a row's trailing button that shows
    /// when the row is hovered. Replaces `.hover(..)` on this element.
    pub fn group_hover(mut self, name: &str, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.pointer.group_hover = Some(name.into());
        self.states.hover = Some(Rc::new(restyle));
        self
    }

    /// Make this element draggable, carrying `payload` to drop targets that
    /// take a `T` (`.on_drop::<T>(..)`). See [`crate::drag`].
    ///
    /// ```
    /// # use secant::prelude::*;
    /// #[derive(Clone)]
    /// struct TabId(u32);
    /// el().draggable(TabId(7)).drag_preview(|| el().size(80.0, 24.0).fill(Tok::Raised));
    /// el().on_drop::<TabId>(|act, tab, _| { let _ = tab.0; });
    /// ```
    pub fn draggable<T: Any + Clone>(mut self, payload: T) -> Self {
        let preview = self.pointer.drag.take().and_then(|d| d.preview);
        self.pointer.drag = Some(DragSpec { independent: false, payload: Rc::new(payload), ty: TypeId::of::<T>(), preview });
        self
    }

    /// Lift just this keyed row when nested inside another draggable item.
    pub fn drag_self_only(mut self) -> Self {
        if let Some(drag) = &mut self.pointer.drag {
            drag.independent = true;
        }
        self
    }

    /// Told when a drag of this element lifts: the press passed the drag
    /// threshold and is a drag now (time for a haptic tap).
    pub fn on_lift(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.pointer.lift = Some(Rc::new(handler));
        self
    }

    /// A lane for drags of a `T` (a sidebar's strip): a drag begun inside
    /// this element's span across finds its drop targets with the pointer
    /// brought back into that span (so the strip's gutters, and the
    /// first `reach` points past its right edge, land on what is beside
    /// them) for as long as the pointer stays no further than `reach` past
    /// its right edge; left of it, however far. Once past, the drag is
    /// free (targets beyond take it, and [`Cx::drag_off_lane`](crate::Cx::drag_off_lane)
    /// says so), until the pointer comes back inside the right edge itself.
    /// An infinite `reach` keeps the drag in the lane at any distance right.
    /// Only the horizontal span counts. One lane per payload type.
    pub fn drag_lane<T: Any>(mut self, reach: f32) -> Self {
        let reach = if reach.is_nan() { 0.0 } else { reach.max(0.0) };
        self.lane = Some(crate::drag::LaneSpec { ty: TypeId::of::<T>(), reach, breakout: None });
        self
    }

    /// Allow a deliberate rightward pull to leave a drag lane before its
    /// outer edge. A smaller return distance keeps it from chattering.
    pub fn lane_breakout(mut self, pull: f32, recapture: f32) -> Self {
        if let Some(lane) = &mut self.lane {
            let pull = pull.max(0.);
            lane.breakout = Some((pull, recapture.max(0.).min(pull)));
        }
        self
    }

    /// Where a landing drag ghost goes ([`Act::land_ghost`](crate::Act::land_ghost)):
    /// its own box springs onto this element's top-left, following it.
    pub fn ghost_lands_here(mut self) -> Self {
        self.lands = true;
        self
    }

    /// What follows the pointer while this element is dragged, drawn above
    /// everything, held where it was grabbed. Without one nothing follows
    /// (drop targets still react).
    pub fn drag_preview(self, preview: impl Fn() -> El + 'static) -> Self {
        self.drag_ghost(move |_| crate::Ghost::new(preview()))
    }

    /// What follows the pointer while this element is dragged, built as a
    /// view (it may read state, the clock and [`Cx::drag_source`]) and
    /// built again whenever what it read changes: a [`Ghost`](crate::Ghost),
    /// laid out at the dragged element's place and drawn above everything.
    pub fn drag_ghost(mut self, ghost: impl Fn(&mut crate::Cx) -> crate::Ghost + 'static) -> Self {
        match &mut self.pointer.drag {
            Some(drag) => drag.preview = Some(Rc::new(ghost)),
            None => self.misuse.push("`.drag_preview(..)` without `.draggable(..)` before it does nothing.".into()),
        }
        self
    }

    fn drop_spec<T: Any>(&mut self) -> &mut DropSpec {
        let ty = TypeId::of::<T>();
        if let Some(i) = self.pointer.drops.iter().position(|d| d.ty == ty) {
            return &mut self.pointer.drops[i];
        }
        self.pointer.drops.push(DropSpec { ty, drop: None, enter: None, leave: None, over: None });
        self.pointer.drops.last_mut().unwrap()
    }

    /// Take drops of a `T`: called on release over this element (the
    /// innermost target for `T` under the pointer).
    pub fn on_drop<T: Any + Clone>(mut self, handler: impl Fn(&mut Act, T, Pointer) + 'static) -> Self {
        self.drop_spec::<T>().drop = Some(Rc::new(move |act, payload, p| {
            if let Some(payload) = payload.downcast_ref::<T>() {
                handler(act, payload.clone(), p);
            }
        }));
        self
    }

    /// A drag carrying a `T` came over this element.
    pub fn on_drag_enter<T: Any>(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.drop_spec::<T>().enter = Some(Rc::new(handler));
        self
    }

    /// The drag carrying a `T` left this element (or ended over it).
    pub fn on_drag_leave<T: Any>(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.drop_spec::<T>().leave = Some(Rc::new(handler));
        self
    }

    /// The drag carrying a `T` moved over this element.
    pub fn on_drag_over<T: Any>(mut self, handler: impl Fn(&mut Act, Pointer) + 'static) -> Self {
        self.drop_spec::<T>().over = Some(Rc::new(handler));
        self
    }

    /// Make the children of this `row` or `column` reorderable by dragging
    /// along it. A wrapping row (`.wrap()`) is a grid: its items follow the
    /// pointer both ways and sort in reading order. While a drag is on, [`Cx::sorting`](crate::Cx::sorting)
    /// (`name`) says where the item would land; render from
    /// [`reorder`](crate::reorder) with keys and `.animate(..)` so the
    /// others spring aside. The dragged item follows the pointer above its
    /// siblings. `.on_reorder(..)` hears the result.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// #[derive(Clone, Default)]
    /// struct Tabs(Vec<String>);
    /// fn tabs(cx: &mut Cx) -> El {
    ///     let tabs = cx.read::<Tabs>().0.clone();
    ///     let shown = secant::reorder(&tabs, cx.sorting("tabs"));
    ///     let rows = each(cx, shown, |t| t.clone(), |_, t| text(t).animate(motion::SNAPPY));
    ///     column().sortable("tabs").children(rows).on_reorder(|act, from, to| {
    ///         act.update::<Tabs>(|t| {
    ///             let moved = t.0.remove(from);
    ///             t.0.insert(to, moved);
    ///         })
    ///     })
    /// }
    /// ```
    pub fn sortable(mut self, name: &str) -> Self {
        let on_reorder = self.pointer.sort.take().and_then(|s| s.on_reorder);
        self.pointer.sort = Some(SortSpec { name: name.into(), on_reorder });
        self
    }

    /// A drag in this `.sortable(..)` list ended with the item at `from`
    /// moved to `to` (indices into the list as it was; never called when
    /// they are equal).
    pub fn on_reorder(mut self, handler: impl Fn(&mut Act, usize, usize) + 'static) -> Self {
        match &mut self.pointer.sort {
            Some(sort) => sort.on_reorder = Some(Rc::new(handler)),
            None => self.misuse.push("`.on_reorder(..)` without `.sortable(..)` before it does nothing.".into()),
        }
        self
    }

    /// Report this element's box to the host every frame under `name`
    /// ([`Ui::reports`](crate::Ui::reports)): where to anchor a native
    /// view, a page, an IME window.
    pub fn report(mut self, name: &str) -> Self {
        self.pointer.report = Some(name.into());
        self
    }

    /// Animate this box toward whatever the view (or a `.hover(..)`,
    /// `.pressed(..)` or `.focused(..)` restyle) says next, with this spring:
    /// position, size, fill and gradient colors, border, radii, shadows,
    /// backdrop, grain, opacity and transform. Animation frames never
    /// rebuild the tree.
    pub fn animate(mut self, spring: Spring) -> Self {
        self.spring = Some(spring);
        self.look_only = false;
        self
    }

    /// Animate only how this box looks (fill, border, radii, shadows,
    /// opacity, transform) with this spring; its position and size land
    /// where layout puts them each frame. For a list row whose hover wash
    /// eases but which moves exactly with the rows and rooms around it.
    pub fn animate_look(mut self, spring: Spring) -> Self {
        self.spring = Some(spring);
        self.look_only = true;
        self
    }

    /// Colors, opacity, borders, shadows and the rest of how it looks go by
    /// this spring, while [`animate`](El::animate)'s still moves, sizes,
    /// scales and turns it: a card that glides over and fades in faster.
    pub fn animate_paint(mut self, spring: Spring) -> Self {
        self.paint_spring = Some(spring);
        self.spring.get_or_insert(spring);
        self
    }

    pub(crate) fn bound(&mut self) -> &mut crate::live::Bound {
        self.bound.get_or_insert_default()
    }

    /// Let a [`Live`](crate::Live) value, or a number derived from some,
    /// move this part of the element. It is read as each frame is painted,
    /// on top of what `.translate(..)`, `.opacity(..)` and `.animate(..)`
    /// give: no spring trails behind it, and no view runs for it.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn drawer(cx: &mut Cx) -> El {
    ///     let x = cx.live("x", -280.0);
    ///     column().width(280.0).fill_height().fill(Tok::Raised)
    ///         .bind(Prop::X, x)
    ///         .bind(Prop::Radius, x.map([0.0, -40.0], [0.0, 24.0]))
    /// }
    /// ```
    pub fn bind(mut self, prop: crate::live::Prop, to: impl Into<crate::live::Driver>) -> Self {
        self.bound().binds.push(crate::live::Bind::Number(prop, to.into()));
        self
    }

    /// Fill it with a color between `from` (at 0) and `to` (at 1), mixed in
    /// Oklab as `along` moves. In place of a plain `.fill(..)`; a gradient
    /// keeps its own colors.
    pub fn bind_fill(mut self, along: impl Into<crate::live::Driver>, from: impl Into<Paint>, to: impl Into<Paint>) -> Self {
        let ends = [from.into(), to.into()];
        if self.look.fill.is_clear() {
            self.look.fill = Fill::Paint(ends[0]);
        }
        self.bound().binds.push(crate::live::Bind::Fill(along.into(), ends));
        self
    }

    /// Text or an icon in an ink between `from` (at 0) and `to` (at 1).
    pub fn bind_ink(mut self, along: impl Into<crate::live::Driver>, from: impl Into<Paint>, to: impl Into<Paint>) -> Self {
        self.bound().binds.push(crate::live::Bind::Ink(along.into(), [from.into(), to.into()]));
        self
    }

    /// The place a shared element comes from: while a
    /// [`hero_to`](El::hero_to) with the same id is on its way, that one is
    /// drawn, and this one's place is kept empty.
    pub fn hero(mut self, id: impl Into<Id>) -> Self {
        self.bound().hero = Some(crate::live::Hero { id: id.into().0.into(), along: None });
        self
    }

    /// A shared element that is `along` the way (0 to 1) from the
    /// [`hero`](El::hero) with the same id to its own place. It is drawn in
    /// the box between the two, with the corners and plain fill between
    /// theirs, and what is inside it scales with its width. Drive it with a
    /// finger, let go anywhere, turn around at any time: it is wherever the
    /// number says. At 0 only the source shows and takes touches. Without a
    /// source on screen it fades in place.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn detail(cx: &mut Cx, open: Live) -> El {
    ///     stack().fill_width().fill_height()
    ///         .gesture(Gesture::drag(open, PanAxis::Vertical).over(-300.0).snap([0.0, 1.0]))
    ///         .child(el().fill_width().height(300.0).fill(Tok::Accent).hero_to("cover", open))
    /// }
    /// ```
    pub fn hero_to(mut self, id: impl Into<Id>, along: impl Into<crate::live::Driver>) -> Self {
        self.bound().hero = Some(crate::live::Hero { id: id.into().0.into(), along: Some(along.into()) });
        self
    }

    /// Answer a [`Gesture`](crate::Gesture) of the fingers on this element.
    /// Call it once for each. They work with fingers
    /// ([`Input::Touch`](crate::Input::Touch)); a mouse presses, drags and
    /// scrolls as it does without them.
    pub fn gesture(mut self, gesture: crate::gesture::Gesture) -> Self {
        self.pointer.gestures.push(gesture);
        self
    }

    /// Where a finger's throw may leave this scroll area: page by page, at
    /// its children, at places you name.
    pub fn scroll_snap(mut self, snap: crate::gesture::Snap) -> Self {
        self.bound().snap = Some(snap);
        self
    }

    /// Slow down sooner after a throw, as carousels do
    /// ([`DECELERATE_FAST`](crate::motion::DECELERATE_FAST)).
    pub fn scroll_fast(mut self) -> Self {
        self.bound().fast = true;
        self
    }

    /// Whether a tap on the status bar may take this scroll area to its top
    /// ([`Ui::scroll_to_top`](crate::Ui::scroll_to_top)). True unless said.
    pub fn scrolls_to_top(mut self, may: bool) -> Self {
        self.bound().keeps_place = !may;
        self
    }

    /// Where this scroll area starts out when it appears, in points from its
    /// content's start: a page that comes back to where
    /// [`Ui::scroll_state`](crate::Ui::scroll_state) last saw it. It is
    /// there in its first frame, no further than it can scroll. Said of one
    /// already in the tree it does nothing.
    pub fn scroll_from(mut self, offset: f32) -> Self {
        self.bound().starts_at = offset;
        self
    }

    /// How the element looks the frame it first appears; its spring takes it
    /// from there to how it is styled. Restyles the look only (opacity,
    /// transform, fill, border, shadow), like `.hover(..)`. Implies
    /// `.animate(motion::SMOOTH)` unless the element already animates.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// let toast = el().size(200.0, 40.0).fill(Tok::Raised)
    ///     .enter(|e| e.opacity(0.0).translate(0.0, 12.0))
    ///     .exit(|e| e.opacity(0.0).scale(0.96));
    /// ```
    pub fn enter(mut self, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.enter = Some(Rc::new(restyle));
        self.spring.get_or_insert(crate::motion::SMOOTH);
        self
    }

    /// How the element looks as it leaves: when a build no longer has it,
    /// it is kept on screen where it was, never hit or focused, while its
    /// spring takes it to this look, and then it is gone. If it comes back
    /// before then, it springs back from where it got to. Implies
    /// `.animate(motion::SMOOTH)` unless the element already animates.
    pub fn exit(mut self, restyle: impl Fn(El) -> El + 'static) -> Self {
        self.exit = Some(Rc::new(restyle));
        self.spring.get_or_insert(crate::motion::SMOOTH);
        self
    }

    /// One element across builds wherever it is: when an element with this
    /// id leaves and another with the same id appears in the same build
    /// (a thumbnail opening into a detail view), the new one starts where
    /// and how the old one was on screen and springs to its own place,
    /// size and look. Implies `.animate(motion::SMOOTH)` unless the element
    /// already animates. Ids are global; the first element with one wins.
    pub fn shared(mut self, id: impl Into<Id>) -> Self {
        self.shared = Some(id.into());
        self.spring.get_or_insert(crate::motion::SMOOTH);
        self
    }

    /// Draw this element in a layer above everything, out of its place in
    /// the tree: not cut by its ancestors' clips, hit first, placed on the
    /// surface or beside its parent. See [`layer`](crate::layer).
    ///
    /// ```
    /// # use secant::prelude::*;
    /// use secant::layer::Place;
    /// fn menu_button(cx: &mut Cx) -> El {
    ///     let open = cx.state("open", || false);
    ///     let mut button = el().size(80.0, 24.0).fill(Tok::Raised).on_press(move |act| open.update(act, |o| *o = !*o));
    ///     if open.get(cx) {
    ///         button = button.child(
    ///             column().layer(Place::MENU).width(160.0).fill(Tok::Raised).role(Role::Menu)
    ///                 .on_dismiss(move |act| open.set(act, false))
    ///                 .child(text("Copy").role(Role::MenuItem)),
    ///         );
    ///     }
    ///     button
    /// }
    /// ```
    pub fn layer(mut self, place: crate::layer::Place) -> Self {
        self.layer = Some(place);
        self
    }

    /// A layer that holds the user until it is dismissed: Tab stays inside
    /// it, it takes focus when it appears and gives it back when it goes,
    /// and nothing under it can be hovered or pressed. Implies `.layer(..)`
    /// on the surface if none was set, and `Role::Dialog` if no role was.
    pub fn modal(mut self) -> Self {
        self.modal = true;
        self.focus_scope = true;
        self.layer.get_or_insert(crate::layer::Place::Surface);
        self.role.get_or_insert(Role::Dialog);
        self
    }

    /// Opt in to being dismissed: `handler` runs on Escape (while this is
    /// the topmost element with one) and on a press outside it and outside
    /// the element it is anchored to. It should close it.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.pointer.dismiss = Some(Rc::new(handler));
        self
    }

    /// A tooltip: `content` is built and shown below this element (a layer,
    /// [`Place::TOOLTIP`](crate::layer::Place::TOOLTIP), never hit) once the
    /// pointer rests on it for [`TOOLTIP_DELAY`](crate::layer::TOOLTIP_DELAY),
    /// at once while tooltips are warm, and hidden by a press or the
    /// pointer leaving. Give `content` its own place with `.layer(..)`.
    pub fn tooltip(mut self, content: impl Fn() -> El + 'static) -> Self {
        self.tooltip = Some(Rc::new(content));
        self
    }

    /// Repeat a motion while shown (a spinner's turn, a pulse, an
    /// indeterminate sweep), sampled from the host clock when painting: no
    /// rebuilds, and `ui.animating()` stays true while it is visible.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// use secant::motion::Cycle;
    /// let spinner = el().size(16.0, 16.0).border(2.0, Tok::Accent).radius(8.0).cycle(Cycle::Spin { period: 0.8 });
    /// ```
    pub fn cycle(mut self, cycle: crate::motion::Cycle) -> Self {
        self.cycle = Some((cycle, 0.0));
        self
    }

    /// [`El::cycle`] started at host time `origin` ([`Cx::now`](crate::Cx::now)
    /// when it began) rather than on the clock's own beat: a glint whose
    /// first pass begins as a load does, a spinner whose turn starts at 0.
    pub fn cycle_from(mut self, cycle: crate::motion::Cycle, origin: f64) -> Self {
        self.cycle = Some((cycle, if origin.is_finite() { origin } else { 0.0 }));
        self
    }

    /// Text only: font size in logical pixels. The default is 13.
    pub fn font_size(mut self, size: f32) -> Self {
        if let Some(text) = &mut self.text {
            text.style.size = size.max(1.0);
        }
        if let Some(field) = &mut self.field {
            field.style.size = size.max(1.0);
        }
        self
    }

    /// Text and fields: the face: [`Font::System`](crate::text::Font),
    /// [`Font::Mono`](crate::text::Font) or a named
    /// [`Font::Family`](crate::text::Font).
    pub fn font(mut self, font: crate::text::Font) -> Self {
        if let Some(text) = &mut self.text {
            text.style.font = font;
        }
        if let Some(field) = &mut self.field {
            field.style.font = font;
        }
        self
    }

    /// Text and fields: slanted.
    pub fn italic(mut self) -> Self {
        if let Some(text) = &mut self.text {
            text.style.italic = true;
        }
        if let Some(field) = &mut self.field {
            field.style.italic = true;
        }
        self
    }

    /// Text only: font weight, 100 to 900. The default is 400.
    pub fn weight(mut self, weight: f32) -> Self {
        if let Some(text) = &mut self.text {
            text.style.weight = weight.clamp(1.0, 1000.0);
        }
        if let Some(field) = &mut self.field {
            field.style.weight = weight.clamp(1.0, 1000.0);
        }
        self
    }

    /// Text and fields: the ink role. The default is `Ink::Primary`. Inks are
    /// solved against what the text actually sits on, including the whole
    /// band of lightness a translucent or blurred surface can show.
    pub fn ink(mut self, ink: impl Into<Paint>) -> Self {
        self.look.ink = ink.into();
        self
    }

    /// Paint this element and everything in it in `theme` instead of the
    /// `Ui`'s: its surfaces, accents, washes and focus ring, and inks solved
    /// against what they sit on, exactly as a `Ui` of that theme would. A
    /// theme further in rules its own subtree. For a sidebar that travels
    /// with a space switch's theme while the rest of the window keeps the
    /// `Ui`'s. (Views read the `Ui`'s theme from `cx.theme()`: a view that
    /// computes colors from it can be given this theme itself.)
    pub fn theme(mut self, theme: &Theme) -> Self {
        self.theme = Some(std::rc::Rc::new(theme.clone()));
        self
    }

    /// The band of lightness this element's own surface shows when it sits
    /// over `under` (its backdrop processed and tinted, then its fill): what
    /// inks on it are solved against. For auditing a style's legibility
    /// without laying anything out.
    pub fn surface_under(&self, theme: &Theme, under: Under) -> Under {
        crate::look::lit(&self.look, theme, under)
    }

    /// Text: break into lines at the available width. A `row` or `column`:
    /// children that do not fit start a new line (gap between lines too).
    pub fn wrap(mut self) -> Self {
        if let Some(text) = &mut self.text {
            text.style.wrap = true;
        } else {
            self.layout.wrap = true;
        }
        self
    }

    /// Text only: stay on one line and end in an ellipsis when the available
    /// width is too small, instead of overflowing.
    pub fn truncate(mut self) -> Self {
        if let Some(text) = &mut self.text {
            text.style.truncate = true;
        }
        self
    }

    /// [`El::truncate`], but the ellipsis takes the place of the middle or
    /// the start: `text(url).truncate_at(Cut::Middle)`. Text with spans is
    /// cut at its end.
    pub fn truncate_at(mut self, cut: Cut) -> Self {
        if let Some(text) = &mut self.text {
            text.style.truncate = true;
            text.style.cut = cut;
        }
        self
    }

    /// Text and one-line fields: stay on one line, and when the box is too narrow, let the
    /// line run to the box's end and fade out over its last `width` points
    /// instead of ending in an ellipsis (a tab title in a sidebar). The fade
    /// is per pixel and drawn only when the text overflows. Left-to-right
    /// text: the fade is at the box's right edge. Part of the look, so a
    /// state can change it and `.animate(..)` moves it. A field fades only
    /// while it isn't focused.
    pub fn fade_end(self, width: f32) -> Self {
        self.fade_end_inset(width, 0.0)
    }

    /// [`fade_end`](El::fade_end), ending `inset` points before the box's
    /// right edge: the line is gone by there, even one that fits the box
    /// but reaches into the inset. For room a floating control takes over
    /// the text's end only some of the time. Give the element a `fade_end`
    /// at rest and move it in a state:
    ///
    /// ```
    /// # use secant::prelude::*;
    /// let row = row().group("row").child(
    ///     text("A long title").fade_end(20.0).group_hover("row", |s| s.fade_end_inset(16.0, 24.0)).animate_look(motion::SNAPPY),
    /// );
    /// ```
    pub fn fade_end_inset(mut self, width: f32, inset: f32) -> Self {
        let width = if width.is_finite() { width.max(1.0) } else { 0.0 };
        let inset = if inset.is_finite() { inset.max(0.0) } else { 0.0 };
        if let Some(text) = &mut self.text {
            text.style.truncate = true;
            text.style.fade = width;
        }
        self.look.fade = (width > 0.0).then_some([width, inset]);
        self
    }

    /// Text only: where each line sits across the text's box. The box is
    /// as wide as the text unless layout makes it wider (`.fill_width()`,
    /// `.width(..)`, a stretching column, wrapping).
    pub fn text_align(mut self, align: crate::text::TextAlign) -> Self {
        if let Some(text) = &mut self.text {
            text.style.align = align;
        }
        self
    }

    /// Text and fields: baseline to baseline as a multiple of the font
    /// size. The default is [`LINE_HEIGHT`](crate::text::LINE_HEIGHT), 1.3.
    /// Values that are not finite and positive keep the default.
    pub fn line_height(mut self, multiple: f32) -> Self {
        let multiple = if multiple.is_finite() && multiple > 0.0 { multiple } else { crate::text::LINE_HEIGHT };
        if let Some(text) = &mut self.text {
            text.style.line_height = multiple;
        }
        if let Some(field) = &mut self.field {
            field.style.line_height = multiple;
        }
        self
    }

    /// Text and fields: extra space after every character, in logical
    /// pixels (negative tightens). Not finite means 0.
    pub fn letter_spacing(mut self, spacing: f32) -> Self {
        let spacing = if spacing.is_finite() { spacing } else { 0.0 };
        if let Some(text) = &mut self.text {
            text.style.letter_spacing = spacing;
        }
        if let Some(field) = &mut self.field {
            field.style.letter_spacing = spacing;
        }
        self
    }

    /// Text only: wrap, and show at most `lines` lines, the last cut short
    /// with an ellipsis when there is more. 0 means no limit.
    pub fn max_lines(mut self, lines: u32) -> Self {
        if let Some(text) = &mut self.text {
            text.style.max_lines = lines;
            text.style.wrap |= lines > 0;
        }
        self
    }

    /// Clip children to this box's rounded shape: nothing they paint shows
    /// outside it, and the pointer cannot reach what is clipped away. A
    /// clipped box may also shrink below its content (its content no longer
    /// sets its minimum size). Without it overflow is visible and reachable.
    pub fn clip(mut self) -> Self {
        self.clip = true;
        self
    }

    /// Make a `column` scroll vertically, or a `row` horizontally, when its
    /// children are larger than it. Clips them. The box needs a bounded size
    /// along that axis (`.height(..)`, `.grow()`, `.fill_height()`, or a
    /// cap, `.max_height(..)`), or it grows with its content and has
    /// nothing to scroll. The offset is the
    /// runtime's: scrolling repaints without rebuilding the tree.
    pub fn scroll(mut self) -> Self {
        if self.dir == Dir::Stack {
            self.misuse.push(
                "`.scroll()` on a `stack()` has no axis to scroll along: use it on a `column()`                  (vertical) or a `row()` (horizontal)."
                    .to_string(),
            );
        } else {
            self.scroll = true;
            self.clip = true;
            if self.role.is_none() {
                self.role = Some(Role::ScrollArea);
            }
        }
        self
    }

    /// Fade this decoration to zero opacity when the named scroll area
    /// has no content beyond this edge. Evaluated at paint time so crossing
    /// an edge never invalidates the list. Use `.animate_look()` for a fade.
    pub fn scroll_indicator(mut self, target: impl Into<String>, edge: crate::ScrollEdge) -> Self {
        self.scroll_indicator = Some(Box::new((target.into(), edge)));
        self.pass_through().decorative()
    }

    /// Take part in keyboard focus: Tab reaches it in tree order, a pointer
    /// press on it or inside it focuses it, and Enter or Space activate its
    /// `on_press`. Fields are focusable already.
    pub fn focusable(mut self) -> Self {
        self.focusable = true;
        self
    }

    /// Focusable by the pointer only: a press on it or inside it (with any
    /// button, so a secondary click too) focuses it, and Enter or Space
    /// activate its `on_press` while it has focus, but Tab passes it by. A
    /// list's rows, which the keyboard reaches some other way.
    pub fn focus_on_press(mut self) -> Self {
        self.focusable = true;
        self.off_walk = true;
        self
    }

    /// A press on it (or inside it) leaves focus where it is, as a macOS
    /// push button: a field keeps its caret while a button beside it
    /// is clicked. Tab still reaches it if it is focusable, and Enter or
    /// Space press it there.
    pub fn press_keeps_focus(mut self) -> Self {
        self.press_keeps_focus = true;
        self
    }

    /// When the focused element in here leaves the tree (a row's Remove
    /// button, with its row), focus goes to the next Tab stop in here, or
    /// the previous one if it was the last, instead of to nothing. With one
    /// inside another the inner is asked first, then the one around it. For
    /// lists whose rows are taken away and pages whose controls come and go.
    /// After a press by pointer it does not go to a field, which would show
    /// a caret nobody asked for.
    pub fn keeps_focus_inside(mut self) -> Self {
        self.keeps_focus_inside = true;
        self
    }

    /// The scroll area keyed `area` is this page's: Page Up and Page Down,
    /// Home and End, and the Up and Down arrows move it wherever focus is in
    /// here, once nothing with focus (a field, a list) wants the key. `area`
    /// may be another element with `page_keys`, for a stand-in beside a page.
    pub fn page_keys(mut self, area: impl Into<Box<str>>) -> Self {
        self.page_keys = Some(area.into());
        self
    }

    /// Trap Tab inside this box: while it is on screen, Tab and Shift-Tab
    /// cycle through the focusable elements inside it only. For modal
    /// content. When several are on screen, the last one (the topmost) wins.
    pub fn focus_scope(mut self) -> Self {
        self.focus_scope = true;
        self
    }

    /// Handle key presses while this element or something inside it has
    /// focus. Presses bubble from the focused element to the root until a
    /// handler returns `Handled::Yes`. Unlike other handlers this one runs
    /// during `ui.input(..)` (still never during a build), because its answer
    /// decides whether the host gets the key back.
    pub fn on_key(mut self, handler: impl Fn(&mut Act, KeyPress) -> Handled + 'static) -> Self {
        self.on_key = Some(Rc::new(handler));
        self
    }

    /// Handle keys going up while this element or something inside it has
    /// focus, bubbling like [`El::on_key`]. `repeat` is false. For
    /// protocols that report releases (a terminal's Kitty keyboard mode),
    /// and for holding a key down.
    pub fn on_key_up(mut self, handler: impl Fn(&mut Act, KeyPress) -> Handled + 'static) -> Self {
        self.on_key_up = Some(Rc::new(handler));
        self
    }

    /// Run `handler` for this key chord (`"cmd-l"`, `"cmd-shift-t"`,
    /// `"escape"`) while focus is on this element or inside it, or, with
    /// nothing focused, when this element is the root. The nearest
    /// declaration to the focus wins. A focused field's own editing keys
    /// (cmd-c, cmd-z, arrows..) come before shortcuts declared around it;
    /// declared on the field itself, a shortcut takes its key from editing
    /// (a command field's `"up"` and `"down"` move through its results).
    pub fn shortcut(mut self, chord: &str, handler: impl Fn(&mut Act) + 'static) -> Self {
        self.shortcuts.push(Shortcut {
            spec: chord.to_string(),
            chord: parse_chord(chord),
            handler: Rc::new(handler),
            through: false,
        });
        self
    }

    /// [`El::shortcut`] that does not claim the key: the handler runs (and
    /// on a field, still takes the key from editing), but `ui.input(..)`
    /// answers `Handled::No`, so an embedding host also acts on it.
    pub fn shortcut_through(mut self, chord: &str, handler: impl Fn(&mut Act) + 'static) -> Self {
        self = self.shortcut(chord, handler);
        if let Some(last) = self.shortcuts.last_mut() {
            last.through = true;
        }
        self
    }

    /// The pointer shape over this element (and its children, unless they
    /// ask for another). `ui.cursor()` tells the host.
    pub fn cursor(mut self, cursor: Cursor) -> Self {
        self.cursor = Some(cursor);
        self.native_cursor = false;
        self
    }

    /// Also request this shape from an embedder which normally keeps its
    /// own cursor. Ordinary hosts see the same shape through `Ui::cursor`.
    pub fn native_cursor(mut self, cursor: Cursor) -> Self {
        self.cursor = Some(cursor);
        self.native_cursor = true;
        self
    }

    /// Field only: the hint shown, in a faint ink, while the value is empty.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        match &mut self.field {
            Some(field) => field.placeholder = placeholder.into(),
            None => self.misuse.push("`.placeholder(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: the ink of the hint, where the faint one says too little.
    pub fn placeholder_ink(mut self, ink: impl Into<Paint>) -> Self {
        match &mut self.field {
            Some(field) => field.placeholder_ink = ink.into(),
            None => self.misuse.push("`.placeholder_ink(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: several lines. Enter inserts a line break and the text
    /// wraps at the field's width.
    pub fn multiline(mut self) -> Self {
        match &mut self.field {
            Some(field) if field.options.secure => {
                self.misuse.push("`.multiline()` on a `.secure()` field: secure fields are one line.".to_string())
            }
            Some(field) => field.multiline = true,
            None => self.misuse.push("`.multiline()` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: a password field. Each character shows as a bullet,
    /// copying and cutting do nothing, compositions are not shown and the
    /// accessibility tree never carries the value. Always one line.
    pub fn secure(mut self) -> Self {
        match &mut self.field {
            Some(field) => {
                field.options.secure = true;
                field.multiline = false;
            }
            None => self.misuse.push("`.secure()` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: the text can be selected, copied and scrolled through
    /// but not changed by typing, pasting, deleting or undo. A handler can
    /// still change its state.
    pub fn read_only(mut self) -> Self {
        match &mut self.field {
            Some(field) => field.options.read_only = true,
            None => self.misuse.push("`.read_only()` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: a press that brings focus to it selects all of its text,
    /// as an address bar does; later presses place the caret.
    pub fn select_on_focus(mut self) -> Self {
        match &mut self.field {
            Some(field) => field.options.select_on_focus = true,
            None => self.misuse.push("`.select_on_focus()` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: multiline, at least `min` lines tall, growing with its
    /// text up to `max` lines (0 for no limit), then scrolling. A height set
    /// on the field wins.
    pub fn lines(mut self, min: u32, max: u32) -> Self {
        match &mut self.field {
            Some(field) if !field.options.secure => {
                let min = min.clamp(1, 10_000);
                field.multiline = true;
                field.options.lines = (min, if max == 0 { 0 } else { max.clamp(min, 10_000) });
            }
            Some(_) => self.misuse.push("`.lines(..)` on a `.secure()` field: secure fields are one line.".to_string()),
            None => self.misuse.push("`.lines(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: paint parts of the text differently: a mention, a tag, a
    /// search operator, a match. `spans` is given the text as shown and
    /// asked again when it changes. A span's ink, background, underline and
    /// strikethrough count; weight, italic and font would move the letters
    /// and do not. A `.secure()` field has no spans.
    ///
    /// ```
    /// # use secant::prelude::*;
    /// fn note(cx: &mut Cx) -> El {
    ///     let text = cx.state("note", String::new);
    ///     field(text).label("Note").multiline().spans(|text| {
    ///         text.match_indices('#')
    ///             .map(|(at, _)| {
    ///                 let end = text[at..].find(' ').map_or(text.len(), |n| at + n);
    ///                 Span::new(at..end).ink(Ink::Accent)
    ///             })
    ///             .collect()
    ///     })
    /// }
    /// ```
    pub fn spans(mut self, spans: impl Fn(&str) -> Vec<crate::text::Span> + 'static) -> Self {
        match &mut self.field {
            Some(field) => field.spans = Some(Rc::new(spans)),
            None => self.misuse.push("`.spans(..)` only applies to a `field(..)`; `rich_text(..)` takes its spans itself.".to_string()),
        }
        self
    }

    /// Field only: mark misspelled words, or not. A `.multiline()` field
    /// does without being asked, once it has had focus, when the host gave
    /// Secant a [`Speller`](crate::Speller); one that takes code or names
    /// says `false`. [`Act::misspelling`] has the word a menu was opened on.
    pub fn spell_check(mut self, check: bool) -> Self {
        match &mut self.field {
            Some(field) => field.options.spell_check = Some(check),
            None => self.misuse.push("`.spell_check(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: called when Enter is pressed in a single-line field.
    pub fn on_submit(mut self, handler: impl Fn(&mut Act) + 'static) -> Self {
        match &mut self.field {
            Some(field) => field.on_submit = Some(Rc::new(handler)),
            None => self.misuse.push("`.on_submit(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: told the field's whole new text after every edit
    /// (typing, deleting, pasting, undo), not when the app sets the value.
    /// Typing what an autocomplete had filled in and selected is an edit
    /// too. What a search runs its query from.
    pub fn on_edit(mut self, handler: impl Fn(&mut Act, &str) + 'static) -> Self {
        match &mut self.field {
            Some(field) => field.on_edit = Some(Rc::new(handler)),
            None => self.misuse.push("`.on_edit(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Field only: the whole text that the arrow key past the end of what is
    /// typed puts in its place (Right, or Left in text that reads that way),
    /// to go on editing: the row highlighted under a search. It is an edit
    /// like typing, and one step to undo. Anywhere else, held down, or with
    /// the same text there already, the key moves the caret. With
    /// `over_selection` it also takes the place of a text that is selected
    /// whole, which the key would otherwise only deselect.
    pub fn completes_to(mut self, text: impl Into<String>, over_selection: bool) -> Self {
        match &mut self.field {
            Some(field) => field.completion = Some(Completion { text: text.into(), over_selection }),
            None => self.misuse.push("`.completes_to(..)` only applies to a `field(..)`.".to_string()),
        }
        self
    }

    /// Put one element inside, after any that are there already.
    pub fn child(mut self, child: impl Into<El>) -> Self {
        self.children.push(child.into());
        self
    }

    /// Put several elements inside, after any that are there already. Takes any
    /// iterator, so an `Option` is a child that may not be there.
    pub fn children<C: Into<El>>(mut self, children: impl IntoIterator<Item = C>) -> Self {
        self.children.extend(children.into_iter().map(Into::into));
        self
    }

    /// A blank element carrying only this one's look, for restyles.
    /// What a restyle changed besides the look, if anything: restyles
    /// only restyle.
    pub(crate) fn layout_changes(&self, base: &El) -> Option<&'static str> {
        if self.width != base.width || self.height != base.height {
            Some("size")
        } else if self.padding != base.padding || self.gap != base.gap {
            Some("padding or gap")
        } else if self.layout != base.layout || self.grow != base.grow || self.offset != base.offset {
            Some("layout")
        } else if !self.children.is_empty() || self.text.is_some() {
            Some("content")
        } else {
            None
        }
    }

    pub(crate) fn with_look(look: Look) -> El {
        let mut el = new(Dir::Column);
        el.look = look;
        el
    }
}

/// Build one keyed element per item. The key function is not optional, so a
/// list without stable identities cannot be written. Each item's view runs in
/// its own scope, so `cx.state(..)` inside it belongs to that item.
pub fn each<T, K: Into<Id>>(
    cx: &mut Cx,
    items: impl IntoIterator<Item = T>,
    key: impl Fn(&T) -> K,
    view: impl Fn(&mut Cx, T) -> El,
) -> Vec<El> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let key: Id = key(&item).into();
        if !seen.insert(key.clone()) {
            cx.diagnose(format!(
                "`each` in scope `{}` produced the key `{}` twice. Keys must be unique among \
                 siblings: use a field that identifies the item, such as its id.",
                cx.scope.join("/"),
                key.0
            ));
            continue;
        }
        let mut el = cx.scope(key.clone(), |cx| view(cx, item));
        el.key = Some(key);
        out.push(el);
    }
    out
}
