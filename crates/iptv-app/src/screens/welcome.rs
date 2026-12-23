//! Before the first playlist: the shelves of the app, empty, and what fills
//! them. They light up as the catalogue is read, each next to its count.
use super::{
    form::{icon_field, labelled, message},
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
use std::{f32::consts::FRAC_PI_2, time::Duration};
use zgx::{
    canvas::GradientStop,
    compose::prelude::*,
    reactive::Signal,
    theme::{Themes, mix},
};

const TILE_GAP: f32 = 12.;
/// More than the widest window shows.
const TILES_MOST: usize = 40;
/// How bright each tile gets once lit, in turn.
const LIGHTS: [f32; 11] = [0.92, 0.5, 0.7, 0.34, 0.82, 0.44, 0.6, 0.28, 0.76, 0.4, 0.55];
/// The light that wanders over the empty shelves, row by row.
const WANDER: [usize; 7] = [1, 4, 2, 0, 5, 3, 6];
const WANDER_STEP: Duration = Duration::from_millis(1500);
/// How bright a tile is while it waits to be lit.
const GLOW: f32 = 0.2;

/// Where things are in the window, under the strip of its buttons.
#[derive(Clone, Copy, PartialEq)]
struct Layout {
    width: f32,
    height: f32,
    /// From the smallest window (0) to a tall one (1).
    tall: f32,
}

impl Layout {
    fn of(app: &App) -> Self {
        let (width, height) = app.viewport.get();
        let height = (height - TITLE_BAR).max(0.);
        Self { width, height, tall: ((height - 568.) / 432.).clamp(0., 1.) }
    }

    fn between(self, small: f32, tall: f32) -> f32 {
        (small + (tall - small) * self.tall).round()
    }

    fn margin(self) -> f32 {
        (self.width * 0.055).clamp(48., 150.).round()
    }

    /// The width of the form and of the counts.
    fn side(self) -> f32 {
        self.between(400., 460.)
    }

    fn shelves_left(self) -> f32 {
        self.margin() + self.side() + (self.width * 0.04).clamp(24., 110.).round()
    }

    fn head(self) -> f32 {
        self.between(64., 120.)
    }

    fn foot(self) -> f32 {
        self.between(76., 130.)
    }

    /// The top and the height of a shelf. Channels are lower and wider.
    fn shelf(self, kind: Kind) -> (f32, f32) {
        let gap = self.between(14., 28.);
        let room = (self.height - self.head() - self.foot() - 2. * gap).max(0.);
        let (channels, posters) = ((room * 0.28).round(), (room * 0.36).round());
        match kind {
            Kind::Live => (self.head(), channels),
            Kind::Movie => (self.head() + channels + gap, posters),
            Kind::Series => (self.head() + channels + posters + 2. * gap, posters),
        }
    }

    fn tile_width(self, kind: Kind) -> f32 {
        let (_, height) = self.shelf(kind);
        let width = if kind == Kind::Live { height * 4. / 3. } else { height * 2. / 3. };
        width.round().max(1.)
    }

    /// Rows start one further than the other, cut by the edge.
    fn tile_left(self, kind: Kind, at: usize) -> f32 {
        let width = self.tile_width(kind);
        let cut = match kind {
            Kind::Live => 0.45,
            Kind::Movie => 0.2,
            Kind::Series => 0.7,
        };
        at as f32 * (width + TILE_GAP) - width * cut
    }

    fn tiles(self, kind: Kind) -> usize {
        let room = self.width - self.shelves_left();
        (0..TILES_MOST).take_while(|at| self.tile_left(kind, *at) < room).count()
    }
}

/// How many titles light the tile `at` of `tiles`: each asks for as many
/// times more than the one before, up to what a large provider has.
fn lit_from(at: usize, tiles: usize) -> usize {
    const FULL: f32 = 20_000.;
    FULL.powf(at as f32 / tiles.saturating_sub(1).max(1) as f32).round() as usize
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

pub fn screen(app: &App, cx: &mut Context) -> View {
    // The form and the counts take each other's place; the shelves stay.
    let counting = with!([app] move || {
        app.setup.stage.with(|stage| !matches!(stage, Stage::Form | Stage::Checking))
    });
    let side = switch(
        counting,
        with!([app] move |counting, cx| {
            let part = follow(cx, 0., Duration::from_millis(300), Ease::Out, || 1.);
            let style = move || Styles::new().opacity(part.get());
            let view = if counting { counts(&app) } else { form(&app) };
            // Around it: it has a style of its own, which this one would replace.
            column().w_full().h_full().items_stretch().child(view.w_full().h_full()).reactive_style(style)
        }),
    );
    let body = div()
        .relative()
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .overflow_hidden()
        .child(shelves(app, cx))
        .child(side.absolute().left(0.).top(0.).w_full().h_full());
    column()
        .w_full()
        .h_full()
        .items_stretch()
        .bg(rgb(BACKGROUND))
        .child(div().w_full().h(TITLE_BAR).shrink_0().window_drag())
        .child(body)
}

// ----------------------------------------------------------------- shelves --

fn shelves(app: &App, cx: &mut Context) -> View {
    // One light at a time, for as long as nothing loads.
    let wander = cx.state(0_usize);
    if !Themes::of(&cx.runtime()).system_preferences().reduced_motion {
        cx.tasks().spawn(with!([app, wander] async move {
            loop {
                zgx::timer::sleep(WANDER_STEP).await;
                if app.setup.stage.get_untracked() == Stage::Form {
                    wander.update(|at| *at += 1);
                }
            }
        }));
    }
    switch(
        with!([app] move || Layout::of(&app)),
        with!([app] move |layout, _| {
            let rows = Kind::ALL.map(|kind| {
                let (top, height) = layout.shelf(kind);
                let tiles = layout.tiles(kind);
                let row = div().absolute().left(0.).top(top).w_full().h(height);
                row.children((0..tiles).map(|at| tile(&app, layout, kind, at, tiles, &wander)).collect::<Vec<_>>())
            });
            // They come out of the dark next to the form.
            let edge = [
                GradientStop { offset: 0., color: rgb(BACKGROUND) },
                GradientStop { offset: 1., color: fade(BACKGROUND, 0.) },
            ];
            let left = layout.shelves_left();
            div()
                .absolute()
                .left(left)
                .top(0.)
                .w(layout.width - left)
                .h(layout.height)
                .overflow_hidden()
                .children(rows)
                .child(
                    div().absolute().left(0.).top(0.).w(layout.between(150., 220.)).h(layout.height).bg_gradient(0., edge),
                )
        }),
    )
    .absolute()
    .left(0.)
    .top(0.)
    .w_full()
    .h_full()
    .pointer_events(false)
}

fn tile(app: &App, layout: Layout, kind: Kind, at: usize, tiles: usize, wander: &Signal<usize>) -> View {
    let (app, wander) = (app.clone(), wander.clone());
    let row = kind as usize;
    component(move |cx| {
        let light = LIGHTS[(at * 3 + row * 4) % LIGHTS.len()];
        let needed = lit_from(at, tiles);
        let before = at.checked_sub(1).map_or(0, |at| lit_from(at, tiles));
        let target = with!([app] move || {
            let count = app.setup.progress.get().count(kind);
            let stage = app.setup.stage.get();
            match reading_now(&app, kind) {
                _ if stage == Stage::Form => {
                    let turn = wander.get();
                    let here = turn % 3 == row && WANDER[turn % WANDER.len()] + 1 == at;
                    if here { GLOW } else { 0. }
                }
                Reading::Done if count > 0 => light,
                _ if count >= needed => light,
                // The next to be lit.
                Reading::Now if count >= before => GLOW,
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
        let light = follow(cx, 0., Duration::from_millis(600), Ease::Out, move || goal.get());
        let (_, height) = layout.shelf(kind);
        let (width, radius) = (layout.tile_width(kind), layout.between(8., 12.));
        // Each fades towards its foot.
        let depth = [
            GradientStop { offset: 0., color: fade(BACKGROUND, 0.) },
            GradientStop { offset: 1., color: fade(BACKGROUND, 0.42) },
        ];
        let shadow = with!([light] move || Styles::new().opacity(light.get()));
        div()
            .absolute()
            .left(layout.tile_left(kind, at))
            .top(0.)
            .size(width, height)
            .rounded(radius)
            .child(
                div()
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(width - 2., height - 2.)
                    .rounded(radius - 1.)
                    .bg_gradient(FRAC_PI_2, depth)
                    .reactive_style(shadow),
            )
            .border_1()
            .reactive_style(move || {
                let light = light.get();
                Styles::new().bg(mix(rgb(CARD), rgb(PRIMARY), light)).border_color(mix(
                    fade(BORDER, 0.8),
                    rgb(PRIMARY),
                    light,
                ))
            })
    })
}

// -------------------------------------------------------------------- form --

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
        with!([typed] move |kind, cx| {
            let half = |label: &str, input: View| labelled(label, input).flex_grow(1.).flex_basis(0.).min_w(0.);
            let fields = column().w_full().gap(16.).items_stretch();
            match kind {
                SourceType::Xtream => fields
                    .child(labelled(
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
                SourceType::M3u => fields.child(labelled(
                    "M3U URL",
                    icon_field(Icon::Link, "M3U URL", "http://example.com/playlist.m3u", typed.address.clone(), |f| {
                        focused(f, cx)
                    }),
                )),
            }
        }),
    )
    .w_full();
    let buttons = switch(
        with!([app] move || app.setup.stage.get() == Stage::Checking),
        with!([app, submit] move |checking, _| {
            let add = primary(None, if checking { "Connecting..." } else { "Add playlist" })
                .h(48.)
                .flex_grow(1.)
                .disabled(checking)
                .on_click(submit.clone());
            let cancel = checking.then(|| quiet("Cancel").h(48.).on_click(with!([app] move || app.change_setup())));
            row().w_full().gap(12.).child(add).when_some(cancel, |view, cancel| view.child(cancel))
        }),
    )
    .w_full();
    let error = app.setup.error.clone();
    let about = "Add your playlist: its channels, movies and series will fill these shelves.";
    let place = with!([app] move || {
        let layout = Layout::of(&app);
        Styles::new().pl(layout.margin())
    });
    let width = with!([app] move || Styles::new().w(Layout::of(&app).side()));
    let title = switch(with!([app] move || Layout::of(&app).between(60., 92.)), |size, _| {
        serif("Nothing on yet", size).letter_spacing(size * -0.025).heading(1)
    });
    column().justify_center().reactive_style(place).child(
        column()
            .items_stretch()
            .reactive_style(width)
            .child(title)
            .child(muted(about, 16.).pt(8.).line_height(24.).text_wrap(true))
            .child(tabs.pt(20.))
            .child(fields.pt(20.))
            .child(buttons.pt(20.))
            .child(message(error).pt(12.))
            .on_event(on_enter(submit)),
    )
}

// ------------------------------------------------------------------ counts --

fn counts(app: &App) -> View {
    switch(
        with!([app] move || Layout::of(&app)),
        with!([app] move |layout, _| {
            let rows = Kind::ALL.map(|kind| count(&app, layout, kind));
            div()
                .relative()
                .w_full()
                .h_full()
                .child(head(&app, layout))
                .children(rows)
                .child(foot(&app, layout))
        }),
    )
}

fn head(app: &App, layout: Layout) -> View {
    let title = with!([app] move || app.setup.stage.with(|stage| match stage {
        Stage::Ready => "Ready to watch",
        Stage::Stopped(_) => "Loading stopped",
        _ => "Filling your shelves",
    }));
    let size = layout.between(30., 44.);
    row()
        .absolute()
        .left(layout.margin())
        .top(0.)
        .h(layout.head() - layout.between(8., 16.))
        .items_center()
        .child(switch(title, move |title, _| serif(title, size).letter_spacing(size * -0.02).heading(1)))
}

fn count(app: &App, layout: Layout, kind: Kind) -> View {
    let (top, height) = layout.shelf(kind);
    let size = (height * 0.6).clamp(48., 128.).round();
    let label = match kind {
        Kind::Live => "Channels",
        Kind::Movie => "Movies",
        Kind::Series => "Series",
    };
    let figure = text_signal(with!([app] move || {
        format!("{}\u{a0}", thousands(app.setup.progress.get().count(kind) as u64))
    }))
    .font_family(SERIF)
    .italic(true)
    .text_size(size)
    .line_height(size)
    .letter_spacing(size * -0.02)
    .reactive_style(with!([app] move || {
        Styles::new().text_color(match reading_now(&app, kind) {
            Reading::Now => rgb(PRIMARY),
            Reading::Done => rgb(TEXT),
            Reading::Waits => match app.setup.progress.get().count(kind) {
                0 => rgb(FAINT),
                _ => rgb(TEXT),
            },
        })
    }));
    let done = switch_or_none(with!([app] move || reading_now(&app, kind) == Reading::Done), |done, _| {
        done.then(|| icon(Icon::Check, 16., PRIMARY))
    });
    column().absolute().left(layout.margin()).top(top).w(layout.side()).h(height).justify_center().child(figure).child(
        row()
            .pt(4.)
            .gap(8.)
            .items_center()
            .child(text(label).text_size(16.).font_weight(500).text_color(rgb(MUTED)))
            .child(done),
    )
}

/// What goes on, and what can be done about it.
fn foot(app: &App, layout: Layout) -> View {
    let line = |content: String| muted(content, 15.).text_wrap(true).flex_shrink(1.).min_w(0.);
    switch(
        with!([app] move || {
            let saving = app.setup.progress.get().step == Step::Saving;
            (app.setup.stage.get(), saving)
        }),
        with!([app] move |(stage, saving), _| {
            let view = row().h_full().gap(12.).items_center();
            let change = |label: &str| quiet(label).on_click(with!([app] move || app.change_setup()));
            match stage {
                Stage::Stopped(error) => view
                    .child(primary(None, "Try again").on_click(with!([app] move || app.retry_setup())))
                    .child(change("Change details"))
                    .child(line(error).text_color(rgb(DANGER)).pl(8.)),
                Stage::Loading if saving => view.child(line("Saving to your library".into())),
                Stage::Loading => view
                    .child(change("Cancel"))
                    .child(line("A large playlist can take a few minutes.".into()).pl(8.)),
                _ => view,
            }
        }),
    )
    .absolute()
    .left(layout.margin())
    .bottom(0.)
    .w(layout.width - 2. * layout.margin())
    .h(layout.foot())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(width: f32, height: f32) -> Layout {
        Layout { width, height, tall: ((height - 568.) / 432.).clamp(0., 1.) }
    }

    #[test]
    fn shelves_hold_in_every_window() {
        for (width, height) in [(940., 568.), (1280., 788.), (2046., 1008.), (2560., 1368.)] {
            let layout = layout(width, height);
            let (top, tall) = layout.shelf(Kind::Series);
            assert!(top + tall <= height - layout.foot() + 1., "{width}x{height}");
            for kind in Kind::ALL {
                let tiles = layout.tiles(kind);
                assert!((3..TILES_MOST).contains(&tiles), "{tiles} at {width}x{height}");
                // The last one reaches the edge.
                assert!(layout.tile_left(kind, tiles) >= width - layout.shelves_left());
            }
        }
    }

    #[test]
    fn a_shelf_is_lit_from_its_first_title_to_a_large_catalogue() {
        assert_eq!((lit_from(0, 10), lit_from(9, 10)), (1, 20_000));
        assert!((1..10).all(|at| lit_from(at, 10) > lit_from(at - 1, 10)));
        assert_eq!(lit_from(0, 1), 1);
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
