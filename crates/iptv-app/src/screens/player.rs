//! The player, in a page or over the whole window: the picture, and the site's
//! controls.
use super::{pip, sidebar::glide};
use crate::{
    app::{App, Peek},
    motion::spinning,
    native::CursorHider,
    playback::{Playing, Stage},
    ui::{rgb, *},
    video, with,
};
use iptv_core::{Item, Target, playback::language, time::timestamp};
use iptv_player::{Entry, Track};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{
    compose::{Placement, PlacementEdge, PlacementSide, prelude::*},
    input::{EventContext, EventPhase, InputEvent, Key, Modifiers, PointerButton},
    reactive::Signal,
    theme::ThemeOverride,
};

/// The controls leave after this long without a move of the mouse.
const HIDE_AFTER: Duration = Duration::from_secs(3);
/// A click on the picture pauses, unless a second one follows: full screen.
const DOUBLE_CLICK: Duration = Duration::from_millis(250);
const SEEK_STEP: f32 = 10.;
const VOLUME_STEP: f32 = 10.;
// Over a picture: the same in both themes.
pub const WHITE: Shade = Shade::fixed(0xffffff);
pub const BLACK: Shade = Shade::fixed(0);
const FIELD: Shade = Shade::fixed(0x171717);
/// Only for the line of the playback and for what is chosen.
const ORANGE: Shade = Shade::fixed(0xfd9057);

pub fn player(app: &App) -> View {
    let open = with!([app] move || app.player_covers());
    switch_or_none(open.clone(), with!([app] move |open, cx| open.then(|| stage(&app, cx))))
        .w_full()
        .h_full()
        .pointer_events_when(open)
}

/// Whether the controls show: while the mouse moves or is on them, while one
/// of their menus is open, and whenever nothing plays.
#[derive(Clone)]
struct Bars {
    app: App,
    awake: Signal<bool>,
    held: Signal<bool>,
    /// The mouse is on the player: elsewhere its cursor never hides.
    over: Signal<bool>,
    menus: [Signal<bool>; 2],
    /// From 0, gone, to 1: the controls come and go in a fade.
    opacity: Signal<f32>,
    /// Where the position bar is dragged to.
    scrub: Signal<Option<f32>>,
    turn: Rc<Cell<u64>>,
}

impl Bars {
    fn new(app: &App, cx: &mut Context) -> Self {
        let menus = [cx.state(false), cx.state(false)];
        let (awake, held) = (cx.state(true), cx.state(false));
        let opacity = glide(
            app,
            cx,
            with!([app, awake, held, menus] move || if shown(&app, &awake, &held, &menus) { 1. } else { 0. }),
        );
        Self {
            app: app.clone(),
            awake,
            held,
            over: cx.state(false),
            menus,
            opacity,
            scrub: cx.state(None),
            turn: Rc::default(),
        }
    }

    fn shown(&self) -> bool {
        shown(&self.app, &self.awake, &self.held, &self.menus)
    }

    fn wake(&self) {
        self.awake.set(true);
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let bars = self.clone();
        self.app.tasks.spawn(async move {
            zgx::timer::sleep(HIDE_AFTER).await;
            if bars.turn.get() == turn {
                bars.awake.set(false);
            }
        });
    }

    /// A strip of controls: hidden with the others, holding them while the
    /// mouse is on it. The keyboard stays with the player.
    fn strip(&self, view: View, shown: impl Fn() -> bool + 'static) -> View {
        let bars = self.clone();
        view.focus_on_press(false)
            .on_event(with!([bars] move |event| match event.event {
                InputEvent::PointerEnter => {
                    bars.held.set(true);
                }
                InputEvent::PointerLeave => {
                    bars.held.set(false);
                }
                _ => {}
            }))
            .reactive_style(move || match bars.opacity.get() {
                opacity if shown() && opacity > 0. => Styles::new().visible().opacity(opacity),
                _ => Styles::new().invisible(),
            })
    }
}

fn shown(app: &App, awake: &Signal<bool>, held: &Signal<bool>, menus: &[Signal<bool>; 2]) -> bool {
    let playback = &app.playback;
    let running = playback.stage.get() == Stage::Playing && !playback.paused.get();
    !running || awake.get() || held.get() || menus.iter().any(Signal::get)
}

/// The picture and its controls.
fn frame(app: &App) -> View {
    overlay()
        .relative()
        .w_full()
        .overflow_hidden()
        .child(video::view(app).w_full().h_full())
        .child(picture_clicks(app))
        .child(message(app))
}

/// The picture in its page, black while there is none here.
pub fn screen(app: &App) -> View {
    let here = with!([app] move || app.plays_in_page());
    let pip = with!([app] move || app.playback.pip.get());
    // A channel's page stays when picture in picture is closed.
    let stopped = with!([app] move || app.channel.get().filter(|_| app.playback.playing.with(Option::is_none)));
    switch(
        move || (here(), pip(), stopped()),
        with!([app] move |shown: (bool, bool, Option<Rc<Item>>), cx| match shown {
            (true, ..) => in_page(&app, cx),
            (_, true, _) => pip::elsewhere(&app),
            (.., Some(channel)) => column()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .bg(rgb(BLACK))
                .text_color(rgb(WHITE))
                .child(boxed("Watch").on_click(with!([app] move || app.play_channel(&channel)))),
            _ => div().bg(rgb(BLACK)),
        }),
    )
}

/// In a page. A channel's has the name and the way out, a title's leaves them
/// to the player.
fn in_page(app: &App, cx: &mut Context) -> View {
    let bars = Bars::new(app, cx);
    bars.wake();
    let on_channel = app.channel.with_untracked(Option::is_some);
    let frame =
        frame(app).h_full().when(!on_channel, |view| view.child(title_bar(app, &bars))).child(controls(app, &bars));
    keyboard_and_mouse(app, bars, column().w_full().h_full().child(frame))
}

fn stage(app: &App, cx: &mut Context) -> View {
    let bars = Bars::new(app, cx);
    bars.wake();
    let frame = frame(app).h_full().child(title_bar(app, &bars)).child(controls(app, &bars));
    keyboard_and_mouse(app, bars, column().w_full().h_full().child(frame))
}

/// `view` with the player's shortcuts, waking the controls as the mouse moves.
fn keyboard_and_mouse(app: &App, bars: Bars, view: View) -> View {
    let keys = with!([app] move |event: &mut EventContext| shortcuts(&app, event));
    let app = app.clone();
    view.bg(rgb(BLACK))
        .text_color(rgb(WHITE))
        .focusable(true)
        .focus(|s| s.stroke(0., rgba(0), StrokeAlign::Inside))
        .on_event(keys)
        .on_event(with!([bars] move |event| {
            match event.event {
                InputEvent::PointerEnter => {
                    bars.over.set(true);
                }
                InputEvent::PointerLeave => {
                    bars.over.set(false);
                }
                _ => {}
            }
            let moved = matches!(event.event, InputEvent::PointerMove { .. } | InputEvent::PointerDown { .. });
            if moved && event.phase != EventPhase::Bubble {
                bars.wake();
            }
        }))
        .on_mount(move |player| {
            // The keyboard comes back here as the control that had it hides.
            let node = player.clone();
            let take_keyboard = with!([app] move || {
                let node = node.clone();
                app.tasks.spawn(async move {
                    zgx::timer::sleep(Duration::from_millis(30)).await;
                    node.focus_with(false);
                });
            });
            player.retain(app.runtime.effect(with!([app, take_keyboard] move || {
                app.playback.stage.with(|_| take_keyboard());
            })));
            player.retain(app.runtime.effect(with!([bars] move || {
                if !bars.shown() {
                    take_keyboard();
                }
            })));
            let cursor = CursorHider::default();
            player.retain(app.runtime.effect(move || cursor.hide(!bars.shown() && bars.over.get())));
        })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    TogglePlay,
    Seek(f32),
    Volume(f32),
    ToggleMute,
    ToggleFullscreen,
    /// Leaves the full screen, then the player.
    Leave,
}

/// The site's shortcuts. A channel has nothing to seek in.
fn action(key: &Key, modifiers: Modifiers, live: bool) -> Option<Action> {
    if modifiers.alt || modifiers.control || modifiers.meta {
        return None;
    }
    let seek = |seconds| (!live).then_some(Action::Seek(seconds));
    match key {
        Key::Escape => Some(Action::Leave),
        Key::ArrowLeft => seek(-SEEK_STEP),
        Key::ArrowRight => seek(SEEK_STEP),
        Key::ArrowUp => Some(Action::Volume(VOLUME_STEP)),
        Key::ArrowDown => Some(Action::Volume(-VOLUME_STEP)),
        Key::Space => Some(Action::TogglePlay),
        Key::Character(typed) => match typed.to_lowercase().as_str() {
            " " | "k" => Some(Action::TogglePlay),
            "j" => seek(-SEEK_STEP),
            "l" => seek(SEEK_STEP),
            "m" => Some(Action::ToggleMute),
            "f" => Some(Action::ToggleFullscreen),
            _ => None,
        },
        _ => None,
    }
}

pub fn shortcuts(app: &App, event: &mut EventContext) {
    // What has the focus answers first: a button to Space, a slider to arrows.
    if event.phase == EventPhase::Capture || event.default_prevented() {
        return;
    }
    let InputEvent::KeyDown { key, modifiers, .. } = &event.event else { return };
    let live = app.playback.playing.with_untracked(|playing| playing.as_ref().is_some_and(Playing::live));
    let Some(action) = action(key, *modifiers, live) else { return };
    if action == Action::TogglePlay && event.phase == EventPhase::Bubble {
        return;
    }
    act(app, action);
    event.prevent_default();
    event.stop_propagation();
}

fn act(app: &App, action: Action) {
    let playback = &app.playback;
    let pip = playback.pip.get_untracked();
    match action {
        Action::ToggleFullscreen | Action::Leave if pip => app.leave_pip(),
        Action::TogglePlay => app.toggle_play(),
        Action::Seek(by) => seek_by(app, by),
        Action::Volume(by) => {
            playback.volume.set((playback.volume.get_untracked() + by).clamp(0., 100.));
            // The slider that says so is in the page.
            if pip {
                app.volume_changed();
            }
        }
        Action::ToggleMute => playback.toggle_mute(),
        Action::ToggleFullscreen => playback.set_fullscreen(!playback.fullscreen.get_untracked()),
        Action::Leave => app.leave_player(),
    }
}

fn seek_by(app: &App, seconds: f32) {
    let playback = &app.playback;
    if matches!(playback.stage.get_untracked(), Stage::Ended | Stage::Failed(_)) {
        return;
    }
    let end = playback.duration.get_untracked();
    if end > 0. {
        playback.seek_to((playback.position.get_untracked() + seconds).clamp(0., end));
    }
}

/// A click pauses, two go full screen without pausing on the way.
fn picture_clicks(app: &App) -> View {
    let (app, turn) = (app.clone(), Rc::new(Cell::new(0_u64)));
    div().absolute().left(0.).top(0.).w_full().h_full().focus_on_press(false).on_event(move |event| {
        if !matches!(event.event, InputEvent::PointerDown { button: PointerButton::Primary, .. }) {
            return;
        }
        let mine = turn.get() + 1;
        turn.set(mine);
        if event.click_count().is_multiple_of(2) {
            app.playback.set_fullscreen(!app.playback.fullscreen.get_untracked());
            return;
        }
        let turn = turn.clone();
        app.tasks.spawn(with!([app] async move {
            zgx::timer::sleep(DOUBLE_CLICK).await;
            let over = matches!(app.playback.stage.get_untracked(), Stage::Ended | Stage::Failed(_));
            if turn.get() == mine && !over {
                app.toggle_play();
            }
        }));
    })
}

/// What stands in for the picture while there is none.
pub fn message(app: &App) -> View {
    let full = || column().absolute().left(0.).top(0.).w_full().h_full().items_center().justify_center();
    let note = |label: &str| {
        row().px(12.).py(6.).rounded(6.).bg(fade(BLACK, 0.6)).child(text(label.to_owned()).text_size(14.))
    };
    let close = with!([app] move || with!([app] move || app.dismiss_player()));
    let again = with!([app] move || with!([app] move || app.play_again()));
    switch_or_none(
        with!([app] move || (app.playback.stage.get(), app.playback.waiting.get())),
        with!([app] move |(stage, waiting), _| match stage {
            Stage::Playing => waiting.then(|| {
                full().pointer_events(false).child(
                    row()
                        .size(56., 56.)
                        .rounded(28.)
                        .items_center()
                        .justify_center()
                        .bg(fade(BLACK, 0.6))
                        .child(spinning(icon(Icon::Loader, 32., WHITE)).accessible_label("Loading")),
                )
            }),
            Stage::Loading => Some(full().pointer_events(false).bg(rgb(BLACK)).child(note("Loading"))),
            Stage::Retrying => {
                Some(full().pointer_events(false).child(note("The channel dropped, trying again")))
            }
            Stage::Failed(error) => Some(
                full()
                    .bg(rgb(BLACK))
                    .gap(12.)
                    .p(24.)
                    .child(icon(Icon::Alert, 24., WHITE))
                    .child(text("This stream can't be played.").text_size(14.))
                    .child(
                        text(error)
                            .text_size(14.)
                            .text_color(fade(WHITE, 0.7))
                            .text_wrap(true)
                            .text_align(TextAlign::Center)
                            .max_w(560.),
                    )
                    .child(
                        row()
                            .gap(8.)
                            .child(boxed("Try again").on_click(again()))
                            .child(boxed("Close").on_click(close())),
                    ),
            ),
            Stage::Ended => {
                let live = app.playback.playing.with_untracked(|p| p.as_ref().is_some_and(Playing::live));
                let (over, restart) =
                    if live { ("The stream has ended.", "Reconnect") } else { ("Ended.", "Watch again") };
                Some(
                    full().bg(rgb(BLACK)).gap(12.).child(text(over).text_size(14.)).child(
                        row()
                            .gap(8.)
                            .child(boxed(restart).on_click(again()))
                            .child(boxed("Close").on_click(close())),
                    ),
                )
            }
        }),
    )
    .absolute()
    .left(0.)
    .top(0.)
    .w_full()
    .h_full()
    .pointer_events_when(with!([app] move || {
        matches!(app.playback.stage.get(), Stage::Ended | Stage::Failed(_))
    }))
}

/// A button over the picture, with nothing around it until the pointer comes.
fn over(label: &str) -> View {
    plain(label)
        .h(32.)
        .shrink_0()
        .items_center()
        .justify_center()
        .rounded(6.)
        .text_color(rgb(WHITE))
        .hover(|s| s.bg(fade(WHITE, 0.16)))
        .focus(|s| s.stroke(2., fade(WHITE, 0.7), StrokeAlign::Outside))
        .disabled_style(|s| s.opacity(0.4))
}

/// One that stands in the middle of the picture, in place of the controls.
pub fn boxed(label: &str) -> View {
    labelled(label).px(12.).bg(fade(WHITE, 0.12)).hover(|s| s.bg(fade(WHITE, 0.24)))
}

fn labelled(label: &str) -> View {
    over(label).px(8.).child(text(label.to_owned()).text_size(14.).font_weight(500))
}

/// Named by its tooltip, which its user adds last: it wraps the button.
pub fn round(symbol: Icon, label: &str) -> View {
    over(label).w(36.).child(icon(symbol, 18., WHITE))
}

/// Black from the edge of the picture, dark enough behind the controls for
/// them to show on a white one, then gone.
pub fn shade(from_top: bool) -> [GradientStop; 3] {
    let at = |offset: f32, alpha| GradientStop {
        offset: if from_top { offset } else { 1. - offset },
        color: fade(BLACK, alpha),
    };
    let mut stops = [at(0., 0.9), at(0.5, 0.6), at(1., 0.)];
    if !from_top {
        stops.reverse();
    }
    stops
}

/// From top to bottom, in zgx's angles.
pub const DOWN: f32 = std::f32::consts::FRAC_PI_2;

fn title_bar(app: &App, bars: &Bars) -> View {
    // A film's page says its name, a series' not which episode plays.
    let name = with!([app] move || {
        let alone = app.playback.fullscreen.get();
        app.playback.playing.with(|playing| match playing {
            Some(Playing { name, target, .. }) if alone || matches!(target, Target::Episode { .. }) => name.clone(),
            _ => String::new(),
        })
    });
    let bar = row()
        .absolute()
        .left(0.)
        .top(0.)
        .w_full()
        .px(16.)
        .pt(12.)
        .pb(40.)
        .gap(12.)
        .items_center()
        .bg_gradient(DOWN, shade(true))
        .child(text_signal(name).text_size(16.).font_weight(600).truncate().flex_grow(1.).flex_basis(0.).min_w(0.))
        .child(episodes(app))
        .child(round(Icon::X, "Close").w(32.).on_click(with!([app] move || app.dismiss_player())).tooltip("Close"));
    bars.strip(bar, || true)
}

/// For a series: the episodes on each side, and whether the next follows.
fn episodes(app: &App) -> View {
    let is_episode = with!([app] move || {
        app.playback.playing.with(|playing| {
            playing.as_ref().is_some_and(|p| matches!(p.target, Target::Episode { .. }))
        })
    });
    let step = |symbol: Icon, label: &'static str, entry: fn(&crate::playback::Around) -> &Option<Entry>| {
        let click = with!([app] move || {
            let entry = app.playback.around.with_untracked(|around| entry(around).clone());
            let source = app.playback.playing.with_untracked(|playing| playing.as_ref().map(|p| p.source_id));
            if let (Some((name, target)), Some(source)) = (entry, source) {
                app.play(source, &name, target);
            }
        });
        round(symbol, label)
            .w(32.)
            .disabled_when(with!([app] move || app.playback.around.with(|around| entry(around).is_none())))
            .on_click(click)
            .tooltip(label)
    };
    let (previous, next) = (
        step(Icon::ChevronLeft, "Previous episode", |around| &around.previous),
        step(Icon::ChevronRight, "Next episode", |around| &around.next),
    );
    let auto = with!([app] move || app.settings.with(|settings| settings.auto_next));
    let follow = plain("Auto next")
        .h(32.)
        .px(4.)
        .gap(8.)
        .items_center()
        .child(switch(auto, |on, _| {
            row()
                .size(14., 14.)
                .rounded(3.)
                .items_center()
                .justify_center()
                .border_1()
                .border_color(if on { rgb(ORANGE) } else { fade(WHITE, 0.6) })
                .bg(if on { rgb(ORANGE) } else { rgba(0) })
                .when(on, |view| view.child(icon(Icon::Check, 11., BLACK)))
        }))
        .child(text("Auto next").text_size(12.))
        .on_click(with!([app] move || app.change_settings(|settings| settings.auto_next = !settings.auto_next, false)));
    row().gap(8.).items_center().child(previous).child(next).child(follow).reactive_style(move || match is_episode() {
        true => Styles::new().flex(),
        false => Styles::new().hidden(),
    })
}

/// zgx's slider with the site's looks: a thin line, filled in `color`, and a
/// round knob over its own square one, out of sight.
fn rail(label: &'static str, value: Signal<f32>, max: f32, width: Option<f32>, color: Shade) -> View {
    component(move |cx| {
        let size = cx.state((0_f32, 0_f32));
        let colors = ThemeOverride::new().with(tok::ACCENT, rgb(color)).with(tok::HOVER, fade(WHITE, 0.3));
        let line = slider(label, value.clone(), 0.0..=max);
        let line = line.w_full().cursor(Cursor::Pointer).h(20.).p(0.).bg(rgba(0)).border(0.).text_color(rgba(0));
        let knob = div().absolute().top(3.).size(14., 14.).rounded(7.).bg(rgb(WHITE)).pointer_events(false);
        // zgx's knob, 10 wide, goes from one end to the other.
        let knob = knob.reactive_style(with!([value, size] move || {
            let travel = (size.get().0 - 10.).max(0.);
            Styles::new().left(value.get() / max * travel - 2.)
        }));
        let runtime = cx.runtime().clone();
        overlay()
            .relative()
            .h(20.)
            .w_full()
            .when_some(width, |view, width| view.w(width).shrink_0())
            .on_mount(move |node| {
                if let Some(observed) = node.observe_size() {
                    node.retain(runtime.effect(move || {
                        size.set(observed.get());
                    }));
                }
            })
            .child(theme_scope(colors, line))
            .child(knob)
    })
}

fn controls(app: &App, bars: &Bars) -> View {
    let is_live = with!([app] move || app.playback.playing.with(|p| p.as_ref().is_some_and(Playing::live)));
    let play = switch(
        with!([app] move || match app.playback.stage.get() {
            Stage::Ended | Stage::Failed(_) => (Icon::Replay, "Watch again"),
            _ if app.playback.paused.get() => (Icon::Play, "Play"),
            _ => (Icon::Pause, "Pause"),
        }),
        with!([app] move |(symbol, label), _| {
            round(symbol, label).on_click(with!([app] move || app.toggle_play())).tooltip(label)
        }),
    );
    let seek = |label: &str, by: f32| labelled(label).on_click(with!([app] move || seek_by(&app, by)));
    let (back, forward) = (seek("-10 s", -SEEK_STEP), seek("+10 s", SEEK_STEP));
    let scrub = bars.scrub.clone();
    let clock = text_signal(with!([app, scrub] move || {
        let (at, end) = (scrub.get().unwrap_or(app.playback.position.get()), app.playback.duration.get());
        format!("{} / {}", timestamp(at as i64), timestamp(end as i64))
    }))
    .px(4.)
    .text_size(14.)
    .font_features(FontFeatures::new([(*b"tnum", 1)]));
    let on_video = |view: View| {
        view.reactive_style(with!([is_live] move || match is_live() {
            true => Styles::new().hidden(),
            false => Styles::new().flex(),
        }))
    };
    let live = text("Live").px(4.).text_size(14.).font_weight(500);
    let live = live.reactive_style(with!([is_live] move || match is_live() {
        true => Styles::new().flex(),
        false => Styles::new().hidden(),
    }));
    let fullscreen = switch(
        with!([app] move || app.playback.fullscreen.get()),
        with!([app] move |on, _| {
            let (symbol, label) =
                if on { (Icon::Minimize, "Exit full screen") } else { (Icon::Maximize, "Full screen") };
            round(symbol, label).on_click(with!([app] move || app.playback.set_fullscreen(!on))).tooltip(label)
        }),
    );
    let [audio_open, subtitles_open] = bars.menus.clone();
    let buttons = row()
        .w_full()
        .gap(4.)
        .items_center()
        .child(play)
        .child(on_video(row().gap(4.).items_center().child(back).child(forward)))
        .child(volume(app).px(8.))
        .child(on_video(clock))
        .child(live)
        .child(div().flex_grow(1.))
        .child(subtitle_menu(app, subtitles_open))
        .child(audio_menu(app, audio_open))
        .child(
            round(Icon::Pip, "Picture in picture")
                .on_click(with!([app] move || app.open_pip()))
                .tooltip("Picture in picture"),
        )
        .child(fullscreen);
    let bar = column()
        .absolute()
        .left(0.)
        .bottom(0.)
        .w_full()
        .px(16.)
        .pb(12.)
        .pt(64.)
        .gap(4.)
        .items_stretch()
        .bg_gradient(DOWN, shade(false))
        .child(on_video(position(app, scrub)))
        .child(buttons);
    // A failure has its own buttons.
    bars.strip(bar, with!([app] move || app.playback.stage.with(|stage| !matches!(stage, Stage::Failed(_)))))
}

/// Follows the playback, and seeks once let go rather than on the way.
fn position(app: &App, scrub: Signal<Option<f32>>) -> View {
    let app = app.clone();
    component(move |cx| {
        // From 0 to 1: the slider's range cannot follow the duration.
        let at = cx.state(0.);
        let dragging = cx.state(false);
        let effect = app.runtime.effect(with!([app, at, dragging] move || {
            let (position, duration) = (app.playback.position.get(), app.playback.duration.get());
            if dragging.get() {
                scrub.set(Some(at.get() * duration));
            } else {
                scrub.set(None);
                at.set(if duration > 0. { position / duration } else { 0. });
            }
        }));
        cx.retain(effect);
        let seek = with!([app, at] move || {
            let duration = app.playback.duration.get_untracked();
            if duration > 0. {
                app.playback.seek_to(at.get_untracked() * duration);
            }
        });
        rail("Position", at, 1., None, ORANGE).on_event(move |event| match &event.event {
            InputEvent::PointerDown { button: PointerButton::Primary, .. } => {
                dragging.set(true);
            }
            InputEvent::KeyDown { key, .. } if moves_slider(key) => {
                dragging.set(true);
            }
            InputEvent::PointerUp { .. } | InputEvent::PointerCancel | InputEvent::KeyUp { .. } | InputEvent::Blur
                if dragging.get_untracked() =>
            {
                seek();
                dragging.set(false);
            }
            _ => {}
        })
    })
}

fn moves_slider(key: &Key) -> bool {
    matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End)
}

fn volume(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let effect = app.runtime.effect(with!([app] move || {
            app.playback.volume.get();
            app.volume_changed();
        }));
        cx.retain(effect);
        let mute = switch(
            with!([app] move || app.playback.muted.get()),
            with!([app] move |muted, _| {
                let (symbol, label) =
                    if muted { (Icon::VolumeOff, "Unmute") } else { (Icon::Volume, "Mute") };
                plain(label)
                    .size(24., 32.)
                    .items_center()
                    .justify_center()
                    .child(icon(symbol, 16., WHITE))
                    .on_click(with!([app] move || app.playback.toggle_mute()))
            }),
        );
        row().gap(6.).items_center().child(mute).child(rail(
            "Volume",
            app.playback.volume.clone(),
            100.,
            Some(80.),
            WHITE,
        ))
    })
}

fn audio_menu(app: &App, open: Signal<bool>) -> View {
    let choices = with!([app] move || {
        app.playback.audio.with(|tracks| match tracks.len() {
            0 | 1 => Vec::new(),
            _ => tracks.iter().map(|track| (Some(track.id), track_label(track), track.selected)).collect(),
        })
    });
    let choose = with!([app] move |id: Option<i64>| {
        if let Some(id) = id {
            app.select_audio(id);
        }
    });
    track_menu("Audio", Icon::Audio, open, choices, choose)
}

fn subtitle_menu(app: &App, open: Signal<bool>) -> View {
    let choices = with!([app] move || {
        app.playback.subtitles.with(|tracks| {
            if tracks.is_empty() {
                return Vec::new();
            }
            let off = (None, "Off".to_owned(), tracks.iter().all(|track| !track.selected));
            let tracks = tracks.iter().map(|track| (Some(track.id), track_label(track), track.selected));
            std::iter::once(off).chain(tracks).collect()
        })
    });
    track_menu("Subtitles", Icon::Captions, open, choices, with!([app] move |id| app.select_subtitle(id)))
}

/// A track, its label, and whether it is the one.
type Choice = (Option<i64>, String, bool);

/// Nothing at all when there is nothing to choose.
fn track_menu(
    label: &'static str,
    symbol: Icon,
    open: Signal<bool>,
    choices: impl Fn() -> Vec<Choice> + Clone + 'static,
    choose: impl Fn(Option<i64>) + Clone + 'static,
) -> View {
    let trigger = round(symbol, label).tooltip(label);
    let entries = keyed(choices.clone(), move |(id, label, chosen): Choice, _| {
        let choose = choose.clone();
        menu_item(label.clone())
            .h(32.)
            .px(8.)
            .gap(8.)
            .items_center()
            .rounded(4.)
            .hover(|s| s.bg(fade(WHITE, 0.12)))
            .child(
                text(label)
                    .text_size(14.)
                    .text_color(rgb(if chosen { ORANGE } else { WHITE }))
                    .truncate()
                    .flex_grow(1.)
                    .flex_basis(0.),
            )
            .when(chosen, |view| view.child(icon(Icon::Check, 14., ORANGE)))
            .on_click(move || choose(id))
    });
    // Over the picture, from the button's right edge: below it, the menu of a
    // full screen has no room.
    let above = Placement { side: PlacementSide::Top, align: PlacementEdge::End, offset: 8. };
    let menu = menu(label, open, trigger)
        .placement(above)
        .w(220.)
        .p(4.)
        .rounded(8.)
        .bg(rgb(FIELD))
        .border_1()
        .border_color(fade(WHITE, 0.2))
        .child(entries.flex_col().w_full().items_stretch());
    row().child(menu).reactive_style(move || match choices().is_empty() {
        true => Styles::new().hidden(),
        false => Styles::new().flex(),
    })
}

/// The track's own name, else its language, else its number.
fn track_label(track: &Track) -> String {
    let title = track.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    let language = track.lang.as_deref().map(language_name).filter(|name| !name.is_empty());
    match (language, title) {
        (Some(language), Some(title)) => format!("{language}, {title}"),
        (Some(language), None) => language,
        (None, Some(title)) => title.to_owned(),
        (None, None) => format!("Track {}", track.id),
    }
}

fn language_name(code: &str) -> String {
    let code = language(code);
    let name = match code.as_str() {
        "fra" => "French",
        "eng" => "English",
        "ara" => "Arabic",
        "spa" => "Spanish",
        "deu" => "German",
        "ita" => "Italian",
        "por" => "Portuguese",
        "nld" => "Dutch",
        "tur" => "Turkish",
        "rus" => "Russian",
        "pol" => "Polish",
        "jpn" => "Japanese",
        "kor" => "Korean",
        "zho" => "Chinese",
        "und" => "",
        other => return other.to_uppercase(),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_the_sites() {
        let press = |key: Key, live| action(&key, Modifiers::default(), live);
        let typed = |text: &str| Key::Character(text.into());
        assert_eq!(press(typed("k"), true), Some(Action::TogglePlay));
        assert_eq!(press(typed("M"), false), Some(Action::ToggleMute));
        assert_eq!(press(typed("f"), false), Some(Action::ToggleFullscreen));
        assert_eq!(press(Key::ArrowRight, false), Some(Action::Seek(10.)));
        assert_eq!(press(Key::ArrowRight, true), None, "a channel");
        assert_eq!(press(Key::ArrowUp, true), Some(Action::Volume(10.)));
        assert_eq!(press(typed("x"), false), None);
        let control = Modifiers { control: true, ..Default::default() };
        assert_eq!(action(&typed("f"), control, false), None, "the search");
    }

    #[test]
    fn tracks_have_a_readable_name() {
        let track = |lang: Option<&str>, title: Option<&str>| Track {
            id: 3,
            kind: iptv_player::TrackKind::Sub,
            codec: None,
            lang: lang.map(Into::into),
            title: title.map(Into::into),
            default: false,
            selected: false,
            channels: None,
            width: None,
            height: None,
        };
        assert_eq!(track_label(&track(Some("fre"), None)), "French");
        assert_eq!(track_label(&track(Some("en"), Some("SDH"))), "English, SDH");
        assert_eq!(track_label(&track(Some("und"), Some(" "))), "Track 3");
        assert_eq!(track_label(&track(Some("swe"), None)), "SWE");
    }
}
