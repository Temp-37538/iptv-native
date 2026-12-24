//! Before the first playlist: the test card, which a television shows when
//! nothing is on. The form is in its middle; then its steps light up as the
//! catalogue is read, a band for each part.
use super::{
    form::{icon_field, labelled},
    shell::TITLE_BAR,
};
use crate::{
    app::{App, Peek},
    motion::{Ease, follow},
    setup::Stage,
    ui::{rgb, *},
    with,
};
use iptv_core::{Kind, SourceType, Step};
use std::time::Duration;
use zgx::{compose::prelude::*, scene::Color, theme::mix};

/// The bars, from the brightest to the darkest as on a real card.
const BARS: [Shade; 6] = [
    Shade::fixed(0xf2e1d4),
    Shade::fixed(0xffbe98),
    Shade::fixed(0xfd9057),
    Shade::fixed(0xb95a2e),
    Shade::fixed(0x6e3219),
    Shade::fixed(0x321810),
];
/// Steps of a band, from dark to bright.
const STEPS: usize = 12;

/// Where things are in the window, under the strip of its buttons.
#[derive(Clone, Copy, PartialEq)]
struct Layout {
    width: f32,
    height: f32,
    /// From the smallest window (0) to a tall one (1).
    tall: f32,
}

impl Layout {
    fn new(width: f32, height: f32) -> Self {
        Self { width, height, tall: ((height - 568.) / 432.).clamp(0., 1.) }
    }

    fn of(app: &App) -> Self {
        let (width, height) = app.viewport.get();
        Self::new(width, (height - TITLE_BAR).max(0.))
    }

    fn between(self, small: f32, tall: f32) -> f32 {
        (small + (tall - small) * self.tall).round()
    }

    /// The side of the round card.
    fn card(self) -> f32 {
        (self.height - 24.).min(self.width - 80.).clamp(400., 960.).round()
    }

    /// The height of its middle, between the cap and the foot.
    fn middle(self) -> f32 {
        self.between(332., 400.)
    }

    fn cap(self) -> f32 {
        ((self.card() - self.middle()) / 2.).round()
    }

    fn form(self) -> f32 {
        self.between(396., 460.)
    }
}

/// How many titles light the step `at`: each asks for as many times more than
/// the one before, up to what a large provider has.
fn lit_from(at: usize) -> usize {
    const FULL: f32 = 20_000.;
    FULL.powf(at as f32 / (STEPS - 1) as f32).round() as usize
}

#[derive(Clone, Copy, PartialEq)]
enum Reading {
    Waits,
    Now,
    Done,
}

/// Where the part `kind` is.
fn reading(stage: &Stage, step: Step, kind: Kind) -> Reading {
    match (stage, step) {
        (Stage::Ready, _) | (Stage::Loading, Step::Saving) => Reading::Done,
        (_, Step::Part(now)) if kind < now => Reading::Done,
        (Stage::Loading, Step::File) => Reading::Now,
        (Stage::Loading, Step::Part(now)) if kind == now => Reading::Now,
        _ => Reading::Waits,
    }
}

fn reading_now(app: &App, kind: Kind) -> Reading {
    app.setup.stage.with(|stage| reading(stage, app.setup.progress.get().step, kind))
}

/// Its sizes follow the window without a rebuild, which would take the cursor
/// out of its field and put the lights out.
fn sized(app: &App, view: View, style: impl Fn(Layout) -> Styles + 'static) -> View {
    view.reactive_style(with!([app] move || style(Layout::of(&app))))
}

pub fn screen(app: &App, _: &mut Context) -> View {
    let round = switch(
        with!([app] move || app.setup.stage.with(|stage| !matches!(stage, Stage::Form | Stage::Checking))),
        with!([app] move |counting, _| {
            let round = column().overflow_hidden().items_stretch().bg(rgb(CARD)).child(cap(&app));
            let round = if counting {
                round.child(bands(&app)).child(state(&app))
            } else {
                round.child(form(&app)).child(bars(&app))
            };
            sized(&app, round, |layout| {
                Styles::new().size(layout.card(), layout.card()).rounded(layout.card() / 2.)
            })
        }),
    );
    let rim =
        sized(app, row().border(2.).border_color(rgb(BORDER)), |layout| Styles::new().rounded(layout.card() / 2. + 2.));
    let card = div()
        .relative()
        .child(switch(with!([app] move || Layout::of(&app)), |layout, _| crosshatch(layout)).w_full().h_full())
        .child(
            row().absolute().left(0.).top(0.).w_full().h_full().items_center().justify_center().child(rim.child(round)),
        );
    column()
        .w_full()
        .h_full()
        .items_stretch()
        .bg(rgb(BACKGROUND))
        .child(div().w_full().h(TITLE_BAR).shrink_0().window_drag())
        .child(card.w_full().flex_grow(1.).flex_basis(0.).min_h(0.).overflow_hidden())
}

/// The lines behind the card: square cells, one crossing at its centre.
fn crosshatch(layout: Layout) -> View {
    let cell = (layout.card() / 10.).round();
    let along = |length: f32| {
        let first = (length / 2.) % cell;
        (0..).map(move |at| first + at as f32 * cell).take_while(move |at| *at < length)
    };
    let color = fade(BORDER, 0.75);
    let down = along(layout.width).map(|x| div().absolute().left(x).top(0.).w(1.).h(layout.height).bg(color));
    let across = along(layout.height).map(|y| div().absolute().left(0.).top(y).w(layout.width).h(1.).bg(color));
    div()
        .absolute()
        .left(0.)
        .top(0.)
        .w_full()
        .h_full()
        .pointer_events(false)
        .children(down.chain(across).collect::<Vec<_>>())
}

fn cap(app: &App) -> View {
    let title = with!([app] move || {
        let title = app.setup.stage.with(|stage| match stage {
            Stage::Form | Stage::Checking => "Add your first playlist",
            Stage::Loading => "Loading your playlist",
            Stage::Stopped(_) => "Loading stopped",
            Stage::Ready => "Ready to watch",
        });
        (title, Layout::of(&app).between(36., 64.))
    });
    let title = switch(title, |(title, size), _| serif(title, size).letter_spacing(size * -0.02).heading(1));
    let cap = column().shrink_0().items_center().justify_end().bg(rgb(PRIMARY)).text_color(rgb(BARS[5])).child(title);
    sized(app, cap, |layout| Styles::new().h(layout.cap()).pb(layout.between(14., 34.)))
}

fn bars(app: &App) -> View {
    let bars = BARS.map(|shade| div().h_full().flex_grow(1.).flex_basis(0.).bg(rgb(shade)));
    // Written over the bars, as the name of a station is.
    let error = switch_or_none(
        with!([app] move || app.setup.error.get().map(|error| (error, Layout::of(&app)))),
        |error, _| {
            error.map(|(error, layout)| {
                row()
                    .mt(layout.between(10., 32.))
                    .px(12.)
                    .py(8.)
                    .max_w(layout.between(340., 460.))
                    .bg(rgb(BACKGROUND))
                    .child(
                        text(error)
                            .text_size(layout.between(13., 15.))
                            .line_height(20.)
                            .text_color(rgb(DANGER))
                            .text_wrap(true)
                            .text_align(TextAlign::Center),
                    )
            })
        },
    );
    let foot = div()
        .relative()
        .w_full()
        .child(row().absolute().left(0.).top(0.).w_full().h_full().items_stretch().children(bars))
        .child(row().absolute().left(0.).top(0.).w_full().justify_center().child(error));
    sized(app, foot, |layout| Styles::new().h(layout.cap()))
}

fn form(app: &App) -> View {
    let typed = app.setup.typed.clone();
    let submit = with!([app] move || app.submit_setup());
    let tab = |kind: SourceType, label: &'static str| {
        let chosen = typed.kind.clone();
        let line = chosen.clone();
        plain(label)
            .h(40.)
            .flex_col()
            .items_stretch()
            .justify_end()
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
            .reactive_style(move || Styles::new().text_color(rgb(if chosen.get() == kind { TEXT } else { MUTED })))
            .hover(|s| s.text_color(rgb(TEXT)))
            .child(text(label).text_size(15.).font_weight(500).pb(11.))
            .child(
                div()
                    .h(2.)
                    .reactive_style(move || Styles::new().bg(if line.get() == kind { rgb(PRIMARY) } else { rgba(0) })),
            )
            .on_click(with!([app] move || {
                if app.setup.stage.get_untracked() == Stage::Form {
                    app.setup.error.set(None);
                    app.setup.typed.kind.set(kind);
                }
            }))
    };
    let tabs = column()
        .items_stretch()
        .child(row().gap(28.).child(tab(SourceType::Xtream, "Xtream Codes")).child(tab(SourceType::M3u, "M3U URL")))
        .child(div().w_full().h(1.).bg(rgb(BORDER)));
    let fields = switch(
        with!([typed] move || typed.kind.get()),
        with!([app, typed] move |kind, cx| {
            // Three rows fit in the smallest window too.
            let field = |label: &str, input: View| {
                let input = sized(&app, input, |layout| Styles::new().h(layout.between(38., 48.)));
                sized(&app, labelled(label, input), |layout| Styles::new().gap(layout.between(5., 8.)))
            };
            let half = |label: &str, input: View| field(label, input).flex_grow(1.).flex_basis(0.).min_w(0.);
            let fields = column().w_full().items_stretch();
            let fields = match kind {
                SourceType::Xtream => fields
                    .child(field(
                        "Server URL",
                        icon_field(Icon::Globe, "Server URL", "http://example.com:8080", typed.server.clone(), |f| {
                            focused(f, cx)
                        }),
                    ))
                    .child(
                        row()
                            .w_full()
                            .gap(16.)
                            .child(half("Username", icon_field(Icon::User, "Username", "", typed.username.clone(), |f| f)))
                            .child(half(
                                "Password",
                                icon_field(Icon::Lock, "Password", "", typed.password.clone(), |f| f.secure(true)),
                            )),
                    ),
                SourceType::M3u => fields.child(field(
                    "M3U URL",
                    icon_field(Icon::Link, "M3U URL", "http://example.com/playlist.m3u", typed.address.clone(), |f| {
                        focused(f, cx)
                    }),
                )),
            };
            let name = icon_field(Icon::List, "Playlist name", "My Playlist", typed.name.clone(), |f| f);
            sized(&app, fields.child(field("Playlist name (optional)", name)), |layout| {
                Styles::new().gap(layout.between(8., 14.))
            })
        }),
    )
    .w_full();
    let buttons = switch(
        with!([app] move || (app.setup.stage.get() == Stage::Checking, Layout::of(&app))),
        with!([app, submit] move |(checking, layout), _| {
            let height = layout.between(42., 48.);
            let add = primary(if checking { "Connecting..." } else { "Add playlist" })
                .h(height)
                .flex_grow(1.)
                .disabled(checking)
                .on_click(submit.clone());
            let cancel = checking.then(|| quiet("Cancel").h(height).on_click(with!([app] move || app.change_setup())));
            row().w_full().gap(12.).child(add).when_some(cancel, |view, cancel| view.child(cancel))
        }),
    )
    .w_full();
    let gap = || sized(app, div().shrink_0(), |layout| Styles::new().h(layout.between(11., 16.)));
    let form = column()
        .items_stretch()
        .child(tabs)
        .child(gap())
        .child(fields)
        .child(gap())
        .child(buttons)
        .on_event(on_enter(submit));
    let form = sized(app, form, |layout| Styles::new().w(layout.form()));
    let middle = column().w_full().shrink_0().items_center().justify_center().child(form);
    sized(app, middle, |layout| Styles::new().h(layout.middle()))
}

fn bands(app: &App) -> View {
    let bands =
        column().w_full().shrink_0().pt(3.).gap(3.).items_stretch().children(Kind::ALL.map(|kind| band(app, kind)));
    sized(app, bands, |layout| Styles::new().h(layout.middle()))
}

/// The steps of a part, and its count over them.
fn band(app: &App, kind: Kind) -> View {
    let steps = (0..STEPS).map(|at| step(app, kind, at)).collect::<Vec<_>>();
    let label = match kind {
        Kind::Live => "channels",
        Kind::Movie => "movies",
        Kind::Series => "series",
    };
    let count = text_signal(with!([app] move || {
        format!("{}\u{a0}", thousands(app.setup.progress.get().count(kind) as u64))
    }))
    .font_family(SERIF)
    .italic(true);
    let count = sized(app, count, |layout| {
        let size = layout.between(40., 60.);
        Styles::new().text_size(size).line_height(size).letter_spacing(size * -0.02)
    });
    let name = row()
        .items_center()
        .justify_center()
        .gap(6.)
        .bg(rgb(BACKGROUND))
        .reactive_style(with!([app] move || {
            let waits = reading_now(&app, kind) == Reading::Waits && app.setup.progress.get().count(kind) == 0;
            let layout = Layout::of(&app);
            Styles::new()
                .size(layout.between(250., 330.), layout.between(56., 82.))
                .text_color(rgb(if waits { FAINT } else { TEXT }))
        }))
        .child(count)
        .child(text(label).text_size(16.).font_weight(500));
    div()
        .relative()
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .child(row().absolute().left(0.).top(0.).w_full().h_full().items_stretch().children(steps))
        .child(row().absolute().left(0.).top(0.).w_full().h_full().items_center().justify_center().child(name))
}

fn step(app: &App, kind: Kind, at: usize) -> View {
    let app = app.clone();
    let step = component(move |cx| {
        let target = with!([app] move || {
            let count = app.setup.progress.get().count(kind);
            let next = at.checked_sub(1).map_or(0, lit_from);
            match reading_now(&app, kind) {
                Reading::Done if count > 0 => 1.,
                _ if count >= lit_from(at) => 1.,
                Reading::Now if count >= next => 0.35,
                _ => 0.,
            }
        });
        // The count changes many times a second, and this seldom: the light is
        // not to start again each time.
        let goal = cx.state(0.);
        let effect = app.runtime.effect(with!([goal] move || {
            goal.set(target());
        }));
        cx.retain(effect);
        let light = follow(cx, 0., Duration::from_millis(400), Ease::Out, move || goal.get());
        let bright: Color = mix(rgb(RAISED_MORE), rgb(PRIMARY), (at + 1) as f32 / STEPS as f32);
        div().w_full().h_full().reactive_style(move || Styles::new().bg(mix(rgb(CARD), bright, light.get())))
    });
    div().h_full().flex_grow(1.).flex_basis(0.).min_w(0.).child(step.w_full().h_full())
}

/// What goes on, and what can be done about it.
fn state(app: &App) -> View {
    let state = switch(
        with!([app] move || {
            (app.setup.stage.get(), app.setup.progress.get().step == Step::Saving, Layout::of(&app))
        }),
        with!([app] move |(stage, saving, layout), _| {
            let line = |content: &str| {
                muted(content, 15.)
                    .max_w(layout.between(330., 420.))
                    .line_height(21.)
                    .text_wrap(true)
                    .text_align(TextAlign::Center)
            };
            let view = column().w_full().h_full().pt(layout.between(16., 32.)).gap(14.).items_center();
            let change = |label: &str| quiet(label).on_click(with!([app] move || app.change_setup()));
            match stage {
                Stage::Stopped(error) => view.child(line(&error).text_color(rgb(DANGER))).child(
                    row()
                        .gap(12.)
                        .child(primary("Try again").on_click(with!([app] move || app.retry_setup())))
                        .child(change("Change details")),
                ),
                Stage::Loading if saving => view.child(line("Saving to your library")),
                Stage::Loading => {
                    view.child(line("A large playlist can take a few minutes.")).child(change("Cancel"))
                }
                // All is there: the card is whole again.
                _ => bars(&app),
            }
        }),
    )
    .w_full();
    sized(app, state, |layout| Styles::new().h(layout.cap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_fits_in_the_round_card() {
        for (width, height) in [(940., 568.), (1280., 788.), (2046., 1008.), (2560., 1368.)] {
            let layout = Layout::new(width, height);
            let (radius, half) = (layout.card() / 2., layout.middle() / 2.);
            let chord = 2. * (radius * radius - half * half).sqrt();
            assert!(layout.card() <= height && chord > layout.form(), "{chord} at {width}x{height}");
        }
    }

    #[test]
    fn a_band_is_lit_from_its_first_title_to_a_large_catalogue() {
        assert_eq!((lit_from(0), lit_from(STEPS - 1)), (1, 20_000));
        assert!((1..STEPS).all(|at| lit_from(at) > lit_from(at - 1)));
    }

    #[test]
    fn parts_are_read_one_after_the_other_but_those_of_a_file() {
        let of = |stage: Stage, step| Kind::ALL.map(|kind| reading(&stage, step, kind));
        use Reading::*;
        assert!(of(Stage::Loading, Step::Connecting) == [Waits, Waits, Waits]);
        assert!(of(Stage::Loading, Step::Part(Kind::Movie)) == [Done, Now, Waits]);
        assert!(of(Stage::Stopped(String::new()), Step::Part(Kind::Movie)) == [Done, Waits, Waits]);
        assert!(of(Stage::Loading, Step::File) == [Now, Now, Now]);
        assert!(of(Stage::Loading, Step::Saving) == [Done, Done, Done]);
    }
}
