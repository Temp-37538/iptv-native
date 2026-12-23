//! The look of the site: its colours, its two typefaces, its small parts.
use crate::{
    app::{App, Key, Load},
    motion::{Ease, QUICK, follow, on_hover, pulsing},
    with,
};
use iptv_core::Theme;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use zgx::{
    compose::{ScrollbarStyle, prelude::*},
    input::{EventContext, InputEvent, Key as KeyboardKey},
    reactive::Signal,
    scene::Color,
    theme::mix,
};

/// A colour of the site, in each of its themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shade {
    dark: u32,
    light: u32,
}

const fn shade(dark: u32, light: u32) -> Shade {
    Shade { dark, light }
}

impl Shade {
    /// The same in both themes.
    pub const fn fixed(color: u32) -> Self {
        shade(color, color)
    }

    fn hex(self) -> u32 {
        match THEME.get() {
            Theme::Dark => self.dark,
            Theme::Light => self.light,
        }
    }
}

thread_local!(static THEME: Cell<Theme> = const { Cell::new(Theme::Dark) });

/// What is drawn from now on takes this theme's colours. What is already
/// there keeps its own: the window is drawn again after a change.
pub fn use_theme(theme: Theme) {
    THEME.set(theme);
}

pub const BACKGROUND: Shade = shade(0x070303, 0xffefe1);
pub const SIDEBAR: Shade = shade(0x0d0705, 0xffe9dd);
/// The link of the page shown, in the sidebar.
pub const SIDEBAR_ACCENT: Shade = shade(0xda8757, 0xf2985f);
pub const ON_SIDEBAR_ACCENT: Shade = shade(0x0e0706, 0x271511);
pub const CARD: Shade = shade(0x140c0b, 0xfff7ec);
pub const RAISED: Shade = shade(0x201715, 0xf5e2d8);
pub const RAISED_MORE: Shade = shade(0x2b201d, 0xeddad0);
pub const BORDER: Shade = shade(0x322927, 0xe5d1c9);
pub const TEXT: Shade = shade(0xf2e1d4, 0x1e100c);
pub const MUTED: Shade = shade(0xad9e94, 0x6e5c57);
pub const PRIMARY: Shade = shade(0xfd9057, 0xe67339);
pub const ON_PRIMARY: Shade = shade(0x0e0706, 0xfff9f4);
pub const DANGER: Shade = shade(0xe15247, 0xd73f36);
pub const SHADOW: Shade = Shade::fixed(0);
pub const SCROLLBAR: Shade = BORDER;

pub const OVERLAY: Shade = shade(0x180f0d, 0xfff9f1);
pub const PRIMARY_HOVER: Shade = shade(0xffa471, 0xf47f46);
const PRIMARY_PRESSED: Shade = shade(0xe67f49, 0xd3652c);
const ON_DANGER: Shade = shade(0xffffff, 0xfff9f4);
const DANGER_HOVER: Shade = shade(0xec665b, 0xe55246);
/// The icon in place of a missing image.
pub const FAINT: Shade = shade(0x5c4c46, 0xbca59c);
pub const SWITCH_OFF: Shade = shade(0x43342f, 0xe5d1c9);
pub const KNOB: Shade = shade(0xf2e1d4, 0xffefe1);

pub const SANS: &str = "Inter";
pub const SERIF: &str = "Instrument Serif";

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }
        impl Icon {
            fn bytes(self) -> &'static [u8] {
                match self { $(Icon::$name => include_bytes!(concat!("../assets/icons/", $file, ".svg"))),* }
            }
        }
    };
}

icons! {
    Alert = "circle-alert", ArrowLeft = "arrow-left", File = "file-text", Globe = "globe", Link = "link-2",
    Lock = "lock", RadioTower = "radio-tower", User = "user",
    Check = "check", ChevronDown = "chevron-down",
    ChevronLeft = "chevron-left", ChevronRight = "chevron-right", ChevronsUpDown = "chevrons-up-down",
    Ellipsis = "ellipsis", EyeOff = "eye-off", Film = "film", Heart = "heart",
    History = "history", Home = "house", List = "list-video", Movies = "clapperboard", Panel = "panel-left",
    Pencil = "pencil", Pin = "pin", Radio = "radio", Clipboard = "clipboard",
    ClipboardCheck = "clipboard-check", Clock = "clock", ExternalLink = "external-link", Play = "play", Plus = "plus", Refresh = "refresh-cw", Search = "search",
    Audio = "audio-lines", Captions = "captions", Maximize = "maximize", Minimize = "minimize", Pause = "pause",
    Replay = "rotate-ccw", Volume = "volume-2", VolumeOff = "volume-x",
    Moon = "moon", Sun = "sun",
    Series = "library", Settings = "settings", Trash = "trash", Tv = "tv", X = "x",
}

fn drawing(icon: Icon, filled: bool) -> Arc<SvgData> {
    thread_local!(static DRAWINGS: RefCell<HashMap<(Icon, bool), Arc<SvgData>>> = RefCell::default());
    DRAWINGS.with_borrow_mut(|drawings| {
        let make = || {
            let mut source = String::from_utf8_lossy(icon.bytes()).into_owned();
            if filled {
                source = source.replace("fill=\"none\"", "fill=\"currentColor\"");
            }
            Arc::new(SvgData::new(source.into_bytes()).expect("bundled icon").current_color())
        };
        drawings.entry((icon, filled)).or_insert_with(make).clone()
    })
}

pub fn icon(icon: Icon, size: f32, color: Shade) -> View {
    svg("", drawing(icon, false)).size(size, size).shrink_0().text_color(rgb(color))
}

/// An icon in the colour of the text around it.
pub fn icon_plain(icon: Icon, size: f32) -> View {
    svg("", drawing(icon, false)).size(size, size).shrink_0()
}

pub fn icon_filled(icon: Icon, size: f32, color: Shade) -> View {
    svg("", drawing(icon, true)).size(size, size).shrink_0().text_color(rgb(color))
}

/// In the place of zgx's own, for the screens to take a `Shade`.
pub fn rgb(color: Shade) -> Color {
    zgx::compose::prelude::rgb(color.hex())
}

pub fn fade(color: Shade, alpha: f32) -> Color {
    rgba((color.hex() << 8) | (alpha * 255.).round() as u32)
}

/// `200,000`
pub fn thousands(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `1 h 52 min`, `2 h` or `48 min`
pub fn duration(seconds: i64) -> String {
    let minutes = (seconds + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{} min", minutes.max(1)),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The site only has the italic of this face. Its last letter leans out of its
/// own width, where zgx cuts it: a space that never wraps gives it room.
pub fn serif(content: impl Into<String>, size: f32) -> View {
    let content = content.into();
    text(format!("{content}\u{a0}"))
        .accessible_label(content)
        .font_family(SERIF)
        .italic(true)
        .text_size(size)
        .line_height(size * 1.12)
        .text_wrap(true)
}

pub fn muted(content: impl Into<String>, size: f32) -> View {
    text(content.into()).text_size(size).text_color(rgb(MUTED))
}

/// A button bare of zgx's own padding and background, under the pointer too:
/// its own hover would take away the background of a chosen one.
pub fn plain(label: impl Into<String>) -> View {
    button().accessible_label(label.into()).p(0.).bg(rgba(0)).cursor(Cursor::Pointer).hover(|s| s.opacity(1.))
}

/// Gives a field the keyboard as it shows, over the first control a dialog
/// would choose.
pub fn focused(field: View, cx: &mut Context) -> View {
    let tasks = cx.tasks();
    field.on_mount(move |field| {
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(30)).await;
            field.focus();
        });
    })
}

/// The site's scrollbar: always there, along the edge of what scrolls. What
/// scrolls keeps its margins inside, for the bar to lie in them.
pub fn edge_bar() -> ScrollbarStyle {
    ScrollbarStyle {
        platform: Some(false),
        thickness: Some(6.),
        strip: Some(10.),
        side: Some(2.),
        ends: Some(0.),
        track_fill: Some(true),
        active_color: Some(true),
        hint: Some(Rc::new(|| true)),
        ..Default::default()
    }
}

fn base(label: &str) -> View {
    plain(label)
        .cursor(Cursor::Pointer)
        .items_center()
        .justify_center()
        .shrink_0()
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .disabled_style(|s| s.opacity(0.45))
}

fn labelled(view: View, symbol: Option<View>, label: &str) -> View {
    view.gap(8.)
        .when_some(symbol, |view, symbol| view.child(symbol))
        .child(text(label.to_owned()).text_size(14.).font_weight(500))
}

pub fn primary(symbol: Option<Icon>, label: &str) -> View {
    let view = base(label).h(36.).px(14.).rounded(6.).bg(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY));
    let view = labelled(view, symbol.map(|symbol| icon_filled_if_play(symbol, ON_PRIMARY)), label);
    tinted(view, rgb(PRIMARY), rgb(PRIMARY_HOVER)).active(|s| s.bg(rgb(PRIMARY_PRESSED)))
}

fn icon_filled_if_play(symbol: Icon, color: Shade) -> View {
    if symbol == Icon::Play { icon_filled(symbol, 15., color) } else { icon(symbol, 16., color) }
}

/// A view whose background goes from one colour to the other under the pointer.
pub fn tinted(view: View, rest: Color, over: Color) -> View {
    on_hover(view, move |part| Styles::new().bg(mix(rest, over, part)))
}

pub fn secondary(symbol: Option<Icon>, label: &str) -> View {
    secondary_on(symbol, label, rgb(CARD), rgb(RAISED))
}

/// The same, on the background given.
pub fn secondary_on(symbol: Option<Icon>, label: &str, rest: Color, over: Color) -> View {
    let view = base(label).h(36.).px(14.).rounded(6.).border_1().border_color(rgb(BORDER));
    let view = labelled(view, symbol.map(|symbol| icon(symbol, 16., MUTED)), label);
    tinted(view, rest, over).active(|s| s.bg(rgb(RAISED_MORE)))
}

pub fn danger(label: &str) -> View {
    let view = base(label).h(36.).px(14.).rounded(6.).text_color(rgb(ON_DANGER));
    tinted(labelled(view, None, label), rgb(DANGER), rgb(DANGER_HOVER))
}

/// A round button with an icon, named by its tooltip.
pub fn icon_button(symbol: Icon, label: &str) -> View {
    icon_button_on(symbol, label, fade(RAISED, 0.))
}

/// The same, on a background of its own.
pub fn icon_button_on(symbol: Icon, label: &str, rest: Color) -> View {
    let view = base(label).size(34., 34.).rounded(17.).child(icon(symbol, 17., MUTED));
    tinted(view, rest, rgb(RAISED)).active(|s| s.bg(rgb(RAISED_MORE)))
}

/// A switch, its knob sliding from one side to the other.
pub fn switch_mark(on: impl Fn() -> bool + 'static, width: f32, knob: f32, margin: f32, off: Shade) -> View {
    let height = knob + 2. * margin;
    component(move |cx| {
        let part = follow(cx, if on() { 1. } else { 0. }, QUICK, Ease::Out, move || if on() { 1. } else { 0. });
        let slide = with!([part] move || Styles::new().ml(margin + (width - knob - 2. * margin) * part.get()));
        row()
            .size(width, height)
            .rounded(height / 2.)
            .shrink_0()
            .items_center()
            .reactive_style(move || Styles::new().bg(mix(rgb(off), rgb(PRIMARY), part.get())))
            .child(div().size(knob, knob).rounded(knob / 2.).bg(rgb(KNOB)).reactive_style(slide))
    })
}

/// The site's small square button, for what goes along a content.
pub fn small(label: &str) -> View {
    base(label).size(32., 32.).rounded(6.).hover(|s| s.bg(rgb(RAISED))).active(|s| s.bg(rgb(RAISED_MORE)))
}

/// A choice among a few, lit when it is the one.
pub fn pill(label: &str, chosen: impl Fn() -> bool + 'static) -> View {
    base(label)
        .h(32.)
        .px(12.)
        .rounded(16.)
        .border_1()
        .reactive_style(move || match chosen() {
            true => Styles::new().bg(rgb(PRIMARY)).border_color(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY)),
            false => Styles::new().bg(rgb(CARD)).border_color(rgb(BORDER)).text_color(rgb(MUTED)),
        })
        .hover(|s| s.brightness(1.1))
        .child(text(label.to_owned()).text_size(13.).font_weight(500))
}

/// Runs `then` when Enter is pressed in a field.
pub fn on_enter(then: impl Fn() + 'static) -> impl FnMut(&mut EventContext) {
    move |event| {
        if matches!(&event.event, InputEvent::KeyDown { key: KeyboardKey::Enter, repeat: false, .. }) {
            event.stop_propagation();
            then();
        }
    }
}

/// A field with a magnifier, and a cross once something is typed.
pub fn search_field(label: &str, value: Signal<String>, height: f32) -> View {
    let radius = height / 2.;
    row()
        .h(height)
        .px(14.)
        .gap(10.)
        .items_center()
        .rounded(radius)
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .child(icon(Icon::Search, 16., MUTED))
        .child(
            text_input(label, value.clone())
                .placeholder(label)
                .placeholder_color(fade(MUTED, 0.7))
                .apply(bare_field)
                .text_size(14.),
        )
        .child(switch_or_none(with!([value] move || !value.with(String::is_empty)), move |typed, _| {
            let clear = with!([value] move || { value.set(String::new()); });
            typed.then(|| icon_button(Icon::X, "Clear").size(24., 24.).on_click(clear))
        }))
}

/// A field drawn by what holds it.
pub fn bare_field(field: View) -> View {
    field
        .p(0.)
        .bg(rgba(0))
        .border(0.)
        .focus(|s| s.border(0.).stroke(0., rgba(0), StrokeAlign::Inside))
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
}

/// A thin bar filled to `ratio`.
pub fn bar(ratio: f32, width: f32) -> View {
    row()
        .w(width)
        .h(4.)
        .rounded(2.)
        .overflow_hidden()
        .bg(fade(TEXT, 0.22))
        .child(div().h_full().w(width * ratio.clamp(0., 1.)).bg(rgb(PRIMARY)))
}

/// Nothing to show, and why.
pub fn empty(symbol: Icon, title: &str, hint: &str) -> View {
    column()
        .w_full()
        .py(80.)
        .items_center()
        .child(icon(symbol, 48., MUTED).opacity(0.3).mb(16.))
        .child(muted(title, 18.).font_weight(500).line_height(28.))
        .child(muted(hint, 14.).line_height(20.).text_wrap(true).text_align(TextAlign::Center))
}

/// A grey block in the place of something that loads.
pub fn block(width: f32, height: f32, radius: f32) -> View {
    div().size(width, height).shrink_0().rounded(radius).bg(rgb(RAISED))
}

/// The lines of a list that loads.
pub fn waiting() -> View {
    let line = |width: f32| {
        row()
            .w_full()
            .gap(16.)
            .items_center()
            .child(block(40., 40., 6.))
            .child(column().gap(8.).child(block(width, 14., 4.)).child(block(width * 0.6, 12., 4.)))
    };
    let lines = column().w_full().gap(20.).accessible_label("Loading").children([240., 320., 200., 280.].map(line));
    pulsing(lines)
}

/// What a worker answered, or that it has not yet, or why it failed.
pub fn loaded<T: 'static>(answer: Signal<Load<T>>, show: impl FnMut(Rc<T>, &mut Context) -> View + 'static) -> View {
    loaded_or(waiting, answer, show)
}

/// The same, `wait` standing where the answer is to come.
pub fn loaded_or<T: 'static>(
    wait: impl Fn() -> View + 'static,
    answer: Signal<Load<T>>,
    mut show: impl FnMut(Rc<T>, &mut Context) -> View + 'static,
) -> View {
    switch(
        move || answer.get(),
        move |state, cx| match state {
            Load::Wait => wait(),
            Load::Ready(value) => show(value, cx),
            Load::Failed(error) => empty(Icon::Alert, "Something went wrong", &error),
        },
    )
    .w_full()
}

/// The heart and the clock of a title, orange once it is in the list.
pub fn list_buttons(app: &App, key: Key) -> View {
    let toggle = |symbol: Icon, on_label: &'static str, off_label: &'static str, favorite: bool| {
        let (app, key) = (app.clone(), key.clone());
        switch(
            with!([app, key] move || {
                let list = if favorite { &app.favorites } else { &app.watch_later };
                list.with(|keys| keys.contains(&key))
            }),
            move |on, _| {
                let click = with!([app, key] move || match favorite {
                    true => app.toggle_favorite(&key),
                    false => app.toggle_watch_later(&key),
                });
                let label = if on { on_label } else { off_label };
                let symbol = match on {
                    // The hands of a filled clock would not show.
                    true if favorite => icon_filled(symbol, 16., PRIMARY),
                    true => icon(symbol, 16., PRIMARY),
                    false => icon(symbol, 16., TEXT),
                };
                let button = base(label).size(32., 32.).rounded(6.).child(symbol);
                tinted(button, fade(RAISED, 0.), fade(RAISED, 0.5)).on_click(click).tooltip(label)
            },
        )
    };
    row().gap(8.).child(toggle(Icon::Clock, "Remove from Watch Later", "Watch Later", false)).child(toggle(
        Icon::Heart,
        "Remove from Favorites",
        "Add to Favorites",
        true,
    ))
}

/// A page that scrolls as a whole.
pub fn page(offset: Signal<f32>, content: View) -> View {
    scroll(offset)
        .scrollbar_style(edge_bar())
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .child(content.w_full().px(40.).pt(24.).pb(48.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_follows_the_theme() {
        assert_eq!(BACKGROUND.hex(), 0x070303);
        use_theme(Theme::Light);
        assert_eq!(BACKGROUND.hex(), 0xffefe1);
    }

    #[test]
    fn numbers_and_durations_read_in_french() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(duration(20), "1 min");
        assert_eq!(duration(2_880), "48 min");
        assert_eq!(duration(6_720), "1 h 52 min");
        assert_eq!(duration(7_200), "2 h");
    }
}
