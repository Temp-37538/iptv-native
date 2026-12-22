//! The look of the site: its colours, its two typefaces, its small parts.
use crate::{
    app::{App, Key, Load},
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
pub const GOLD: Shade = shade(0xe7b551, 0xe9ab2b);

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
    Alert = "circle-alert", Bookmark = "bookmark", Check = "check", ChevronDown = "chevron-down",
    ChevronLeft = "chevron-left", ChevronRight = "chevron-right", ChevronsUpDown = "chevrons-up-down",
    Done = "circle-check", Ellipsis = "ellipsis", EyeOff = "eye-off", Film = "film", Heart = "heart",
    History = "history", Home = "house", List = "list-video", Movies = "clapperboard", Panel = "panel-left",
    Pencil = "pencil", Pin = "pin", Radio = "radio", Clipboard = "clipboard",
    ClipboardCheck = "clipboard-check", Clock = "clock", ExternalLink = "external-link", Play = "play", Plus = "plus", Refresh = "refresh-cw", Search = "search",
    Audio = "audio-lines", Captions = "captions", Maximize = "maximize", Minimize = "minimize", Pause = "pause",
    Replay = "rotate-ccw", Volume = "volume-2", VolumeOff = "volume-x",
    Series = "library", Settings = "settings", Star = "star", Trash = "trash", Tv = "tv", X = "x",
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

/// `200 000`
pub fn thousands(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

/// `1 h 52` or `48 min`
pub fn duration(seconds: i64) -> String {
    let minutes = (seconds + 30) / 60;
    if minutes < 60 { format!("{} min", minutes.max(1)) } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

pub fn serif(content: impl Into<String>, size: f32) -> View {
    text(content.into()).font_family(SERIF).text_size(size).line_height(size * 1.12).text_wrap(true)
}

pub fn muted(content: impl Into<String>, size: f32) -> View {
    text(content.into()).text_size(size).text_color(rgb(MUTED))
}

pub fn section(title: &str) -> View {
    serif(title, 26.).heading(2)
}

/// A button bare of zgx's own padding and background.
pub fn plain(label: impl Into<String>) -> View {
    button().accessible_label(label.into()).p(0.).bg(rgba(0)).cursor(Cursor::Pointer)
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

/// The same thin bar everywhere, over the content.
pub fn thin_bar() -> ScrollbarStyle {
    ScrollbarStyle {
        platform: Some(false),
        thickness: Some(5.),
        active_thickness: Some(8.),
        track_fill: Some(false),
        always_overlay: Some(true),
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
    let view = base(label).h(40.).px(18.).rounded(20.).bg(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY));
    labelled(view, symbol.map(|symbol| icon_filled_if_play(symbol, ON_PRIMARY)), label)
        .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
        .active(|s| s.bg(rgb(PRIMARY_PRESSED)))
}

fn icon_filled_if_play(symbol: Icon, color: Shade) -> View {
    if symbol == Icon::Play { icon_filled(symbol, 15., color) } else { icon(symbol, 16., color) }
}

pub fn secondary(symbol: Option<Icon>, label: &str) -> View {
    let view = base(label).h(40.).px(16.).rounded(20.).bg(rgb(CARD)).border_1().border_color(rgb(BORDER));
    labelled(view, symbol.map(|symbol| icon(symbol, 16., MUTED)), label)
        .hover(|s| s.bg(rgb(RAISED)))
        .active(|s| s.bg(rgb(RAISED_MORE)))
}

pub fn danger(label: &str) -> View {
    let view = base(label).h(40.).px(18.).rounded(20.).bg(rgb(DANGER)).text_color(rgb(ON_DANGER));
    labelled(view, None, label).hover(|s| s.bg(rgb(DANGER_HOVER)))
}

/// A round button with an icon, named by its tooltip.
pub fn icon_button(symbol: Icon, label: &str) -> View {
    base(label)
        .size(34., 34.)
        .rounded(17.)
        .hover(|s| s.bg(rgb(RAISED)))
        .active(|s| s.bg(rgb(RAISED_MORE)))
        .child(icon(symbol, 17., MUTED))
}

/// The site's small square button, for what goes along a content.
pub fn small(label: &str) -> View {
    base(label).size(32., 32.).rounded(6.).hover(|s| s.bg(rgb(RAISED))).active(|s| s.bg(rgb(RAISED_MORE)))
}

/// A choice among a few, lit when it is the one.
pub fn pill(label: &str, chosen: impl Fn() -> bool + 'static) -> View {
    base(label)
        .h(34.)
        .px(14.)
        .rounded(17.)
        .border_1()
        .reactive_style(move || match chosen() {
            true => Styles::new().bg(rgb(PRIMARY)).border_color(rgb(PRIMARY)).text_color(rgb(ON_PRIMARY)),
            false => Styles::new().bg(rgb(CARD)).border_color(rgb(BORDER)).text_color(rgb(TEXT)),
        })
        .child(text(label.to_owned()).text_size(13.).font_weight(500))
}

pub fn field(label: &str, placeholder: &str, value: Signal<String>) -> View {
    text_input(label, value)
        .placeholder(placeholder)
        .placeholder_color(fade(MUTED, 0.6))
        .h(40.)
        .px(14.)
        .py(10.)
        .rounded(10.)
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(14.)
        .focus(|s| s.border_color(rgb(PRIMARY)))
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
            typed.then(|| icon_button(Icon::X, "Effacer").size(24., 24.).on_click(clear))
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
        .py(72.)
        .gap(12.)
        .items_center()
        .child(
            row()
                .size(64., 64.)
                .rounded(32.)
                .bg(rgb(CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .items_center()
                .justify_center()
                .child(icon(symbol, 26., MUTED)),
        )
        .child(serif(title, 26.))
        .child(muted(hint, 14.).text_wrap(true).text_align(TextAlign::Center).max_w(420.))
}

pub fn waiting() -> View {
    column().w_full().py(72.).items_center().child(muted("Chargement", 14.))
}

/// What a worker answered, or that it has not yet, or why it failed.
pub fn loaded<T: 'static>(
    answer: Signal<Load<T>>,
    mut show: impl FnMut(Rc<T>, &mut Context) -> View + 'static,
) -> View {
    switch(
        move || answer.get(),
        move |state, cx| match state {
            Load::Wait => waiting(),
            Load::Ready(value) => show(value, cx),
            Load::Failed(error) => empty(Icon::Alert, "Ça n'a pas marché", &error),
        },
    )
    .w_full()
}

/// The heart and the bookmark of a title.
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
                let mark = match (on, favorite) {
                    (true, true) => icon_filled(symbol, 16., PRIMARY),
                    (true, false) => icon(symbol, 16., PRIMARY),
                    (false, _) => icon_plain(symbol, 16.),
                };
                small(label).child(mark).on_click(click).tooltip(label)
            },
        )
    };
    row()
        .gap(8.)
        .child(toggle(Icon::Clock, "Retirer de À regarder plus tard", "À regarder plus tard", false))
        .child(toggle(Icon::Heart, "Retirer des favoris", "Ajouter aux favoris", true))
}

/// A page that scrolls as a whole.
pub fn page(offset: Signal<f32>, content: View) -> View {
    scroll(offset)
        .scrollbar_style(thin_bar())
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
        assert_eq!(thousands(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(duration(20), "1 min");
        assert_eq!(duration(2_880), "48 min");
        assert_eq!(duration(6_720), "1 h 52");
    }
}
