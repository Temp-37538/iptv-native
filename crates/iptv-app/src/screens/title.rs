//! The page of a film or a series.
use super::{
    browse::filling,
    cards::{content_width, kind_icon, placeholder},
    header,
    parts::{NARROW, copy_link, counted, ghost, page_title, section_title},
    player,
    shell::TITLE_BAR,
};
use crate::{
    app::{App, Load, Peek, Spot, key},
    media::picture,
    motion::{Ease, QUICK, pulsing, watch_pointer, while_on},
    ui::{rgb, *},
    with,
};
use iptv_core::{
    Details, Episode, Item, Kind, Movie, Resume, Series, Target,
    progress::{NextKind, episode_label},
    time::timestamp,
};
use std::{cell::Cell, collections::HashMap, rc::Rc};
use zgx::{
    compose::{RowAlign, ScrollIntoView, prelude::*, switch_keeping_focus},
    reactive::Signal,
    scene::{BoxShadow, Insets, Transform},
    theme::mix,
};

/// The poster beside the text, a part of a wide page, then over the text in a
/// narrower window.
const POSTER: f32 = 304.;
const POSTER_PART: f32 = 0.25;
const POSTER_WIDEST: f32 = 560.;
const POSTER_ALONE: f32 = 320.;
const GAP: f32 = 56.;
const SIDE_BY_SIDE: f32 = 1280.;
/// What stays above and below the picture for it to show whole, with a few lines
/// of text over it beside the poster.
const AROUND: f32 = TITLE_BAR + header::HEIGHT + 304.;
const AROUND_ALONE: f32 = TITLE_BAR + header::HEIGHT + 34.;

struct Film {
    movie: Movie,
    resume: Option<Resume>,
}

struct Show {
    series: Series,
    progress: HashMap<String, Resume>,
    next: Option<(String, NextKind)>,
}

impl Show {
    fn episodes(&self, season: i64) -> &[Episode] {
        self.series.seasons.iter().find(|known| known.number == season).map_or(&[], |season| &season.episodes)
    }

    fn resume(&self, episode: &Episode) -> Option<Resume> {
        self.progress.get(&episode.id).copied()
    }
}

/// The first answer: a page built on it stays, with what plays in it, when a
/// later one comes.
fn first<T: 'static>(app: &App, answer: &Signal<Load<T>>, cx: &mut Context) -> Signal<Load<T>> {
    let first = cx.state(Load::Wait);
    let effect = app.runtime.effect(with!([answer, first] move || {
        let answer = answer.get();
        if !matches!(first.get_untracked(), Load::Ready(_)) {
            first.set(answer);
        }
    }));
    cx.retain(effect);
    first
}

/// An episode, and what was watched of it.
type Watched = (Episode, Option<Resume>);

/// The answer to show now: a later one that failed changes nothing.
fn newest<T: 'static>(first: &Rc<T>, latest: &Signal<Load<T>>) -> impl Fn() -> Rc<T> + Clone + 'static {
    with!([first, latest] move || match latest.get() {
        Load::Ready(newest) => newest,
        _ => first.clone(),
    })
}

pub fn screen(app: &App, item: Rc<Item>, cx: &mut Context) -> View {
    let (offset, top) = (app.offset(Spot::Title(key(&item))), cx.state(0.));
    let waiting = move || page(top.clone(), waiting_title());
    // The page scrolls once it has its content: shorter, it would lose its
    // place.
    let body = match item.kind {
        Kind::Series => {
            let show = app.watch_page(
                cx,
                key(&item),
                with!([app, item] move || {
                    app.version.get();
                    let (source, id) = (item.source_id, item.id.clone());
                    move |engine: &iptv_core::Engine| {
                        let series = engine.series_kept(source, &id)?;
                        let progress = engine.series_progress(source, &id)?;
                        let next = engine.next_episode(source, &series)?;
                        Ok(Show { series, progress, next })
                    }
                }),
            );
            loaded_or(
                waiting,
                first(app, &show, cx),
                with!([app, item] move |first: Rc<Show>, _| {
                    page(offset.clone(), series_page(&app, &item, &first, &show, &offset))
                }),
            )
        }
        _ => {
            let film = app.watch_page(
                cx,
                key(&item),
                with!([app, item] move || {
                    app.version.get();
                    let (source, id) = (item.source_id, item.id.clone());
                    move |engine: &iptv_core::Engine| {
                        let movie = engine.movie_kept(source, &id)?;
                        Ok(Film { movie, resume: engine.resume(source, &Target::Movie { id })? })
                    }
                }),
            );
            loaded_or(
                waiting,
                first(app, &film, cx),
                with!([app, item] move |first: Rc<Film>, _| {
                    page(offset.clone(), film_page(&app, &item, &first, &film))
                }),
            )
        }
    };
    filling(body)
}

fn non_empty<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.trim().is_empty() { second } else { first }
}

/// The poster on the left and what stays under it, the rest beside it. What
/// is said `about` the title follows its provider.
fn layout(
    app: &App,
    item: &Rc<Item>,
    about: impl Fn() -> (Details, Vec<String>) + Clone + 'static,
    under: Option<View>,
    rest: View,
) -> View {
    let symbol = kind_icon(item.kind);
    let poster = switch(
        with!([app, item, about] move || (poster_width(&app), about().0.poster.or_else(|| item.image.clone()))),
        with!([app] move |(width, image), _| {
            let size = (width - 2., width * 1.5 - 2.);
            let picture = picture(&app, image.as_deref(), ObjectFit::Cover, size, 15., placeholder(symbol, 48.));
            div().rounded(16.).border_1().border_color(fade(BORDER, 0.4)).shadow(deep_shadow()).child(picture)
        }),
    );
    let facts = switch_or_none(with!([about] move || about().1), |facts, _| {
        let facts: Vec<View> = facts.into_iter().map(|fact| muted(fact, 12.).font_weight(500)).collect();
        (!facts.is_empty()).then(|| row().pt(20.).gap(24.).flex_wrap().justify_center().children(facts))
    });
    let left = column()
        .shrink_0()
        .items_stretch()
        .child(poster)
        .child(facts)
        .child(
            row()
                .mt(20.)
                .pt(20.)
                .gap(8.)
                .justify_center()
                .border_edges(Insets { top: 1., ..Default::default() })
                .border_color(fade(BORDER, 0.5))
                // A series has no address of its own: its episodes do.
                .when(item.kind == Kind::Movie, |view| {
                    let target = Target::Movie { id: item.id.clone() };
                    view.child(copy_link(app, item.source_id, target, rgb(TEXT)))
                })
                .child(list_buttons(app, item)),
        )
        .when_some(under, |view, under| view.child(under.mt(20.)))
        .reactive_style(with!([app] move || match side_by_side(&app) {
            true => Styles::new().w(poster_width(&app)).sticky_top(24.),
            false => Styles::new().w(POSTER_ALONE).align_self(zgx::scene::Align::Center),
        }));
    let words = switch(move || about().0, with!([item] move |details, _| words(&item, &details)));
    let right = column()
        .min_w(0.)
        .items_stretch()
        .child(words)
        .child(rest)
        .reactive_style(with!([app] move || Styles::new().w(text_width(&app))));
    div().w_full().child(left).child(right).reactive_style(with!([app] move || match side_by_side(&app) {
        true => Styles::new().flex_row().items_start().gap(GAP),
        false => Styles::new().flex_col().items_stretch().gap(40.),
    }))
}

fn words(item: &Item, details: &Details) -> View {
    let genres = details.genres.join(" · ").to_uppercase();
    column()
        .items_stretch()
        .child(page_title(non_empty(&details.name, &item.name)))
        .when(!genres.is_empty(), |view| {
            view.child(muted(genres, 12.).font_weight(500).letter_spacing(0.3).text_wrap(true).pt(16.))
        })
        .when(!details.plot.trim().is_empty(), |view| {
            view.child(
                text(details.plot.trim().to_owned())
                    .text_size(15.6)
                    .line_height(25.35)
                    .text_wrap(true)
                    .text_color(fade(TEXT, 0.8))
                    .max_w(640.)
                    .pt(24.),
            )
        })
}

fn side_by_side(app: &App) -> bool {
    app.viewport.get().0 >= SIDE_BY_SIDE
}

/// By steps, for the poster not to be drawn again at each point of a resize.
fn poster_width(app: &App) -> f32 {
    match side_by_side(app) {
        true => ((content_width(app) * POSTER_PART).clamp(POSTER, POSTER_WIDEST) / 8.).floor() * 8.,
        false => POSTER_ALONE,
    }
}

/// What the text and the picture beside the poster share.
fn text_width(app: &App) -> f32 {
    content_width(app) - if side_by_side(app) { poster_width(app) + GAP } else { 0. }
}

/// The picture of what plays, or its frame: as large as shows whole in the
/// window, by steps as well.
fn picture_size(app: &App) -> (f32, f32) {
    let around = if side_by_side(app) { AROUND } else { AROUND_ALONE };
    let whole = (app.viewport.get().1 - around) * 16. / 9.;
    let width = (text_width(app).min(whole.max(NARROW)) / 8.).floor() * 8.;
    (width, (width * 0.5625).round())
}

fn is_watching(app: &App, item: &Item) -> bool {
    app.playback.playing.with(|playing| playing.as_ref().is_some_and(|playing| playing.is_of(item)))
}

/// What plays, in the place of the frame.
fn watched(app: &App) -> View {
    player::screen(app)
        .rounded(16.)
        .overflow_hidden()
        .border_1()
        .border_color(fade(BORDER, 0.4))
        .shadow(deep_shadow())
        .reactive_style(with!([app] move || {
            let (width, height) = picture_size(&app);
            Styles::new().size(width, height)
        }))
        // Asked for from further down the page, or gone under the poster.
        .on_mount(with!([app] move |player| {
            let (node, first) = (player.clone(), Cell::new(true));
            player.retain(app.runtime.effect(with!([app] move || {
                let asked = app.title_asked.get();
                picture_size(&app);
                // Shown again as it was left: the page stays where it is.
                if app.title_shown.replace(asked) == asked && first.replace(false) {
                    return;
                }
                first.set(false);
                let node = node.clone();
                // Once it has its place in the page.
                app.tasks.spawn(async move {
                    zgx::timer::sleep(std::time::Duration::from_millis(30)).await;
                    node.scroll_into_view(ScrollIntoView { block: RowAlign::Nearest, ..Default::default() });
                });
            })));
        }))
}

fn deep_shadow() -> BoxShadow {
    BoxShadow { color: fade(SHADOW, 0.5), offset: Transform { x: 0., y: 25. }, blur_radius: 25., spread: -12. }
}

fn waiting_title() -> View {
    let text = column()
        .gap(16.)
        .child(block(380., 48., 6.))
        .child(block(140., 12., 4.))
        .child(block(560., 14., 4.).mt(12.))
        .child(block(600., 14., 4.))
        .child(block(420., 14., 4.));
    pulsing(
        row().gap(GAP).items_start().accessible_label("Loading").child(block(POSTER, POSTER * 1.5, 16.)).child(text),
    )
}

fn people(about: &(impl Fn() -> (Details, Vec<String>) + Clone + 'static)) -> View {
    switch(with!([about] move || about().0), |details, _| cast(&details))
}

fn cast(details: &Details) -> View {
    let parts = [("Director", &details.directors), ("Cast", &details.cast)];
    let parts: Vec<View> = parts
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(label, names)| {
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .gap(6.)
                .child(serif(label, 16.).line_height(24.).text_color(fade(TEXT, 0.8)))
                .child(text(names.join(", ")).text_size(14.).text_wrap(true).line_height(20.))
        })
        .collect();
    if parts.is_empty() {
        return column();
    }
    row()
        .w_full()
        .mt(32.)
        .py(24.)
        .gap(32.)
        .items_start()
        .border_edges(Insets { top: 1., bottom: 1., ..Default::default() })
        .border_color(fade(BORDER, 0.5))
        .children(parts)
}

/// Built on the `first` answer, as is a series; the rest follows the `latest`.
fn film_page(app: &App, item: &Rc<Item>, first: &Rc<Film>, latest: &Signal<Load<Film>>) -> View {
    let film = newest(first, latest);
    let about = with!([film] move || {
        let Movie { details, duration: length, .. } = film().movie.clone();
        let mut facts = Vec::new();
        if length > 0 {
            facts.push(duration(length));
        }
        facts.extend(details.release_date.get(..4).map(str::to_owned));
        (details, facts)
    });
    let name = non_empty(&first.movie.details.name, &item.name).to_owned();
    let play = with!([app, item] move || {
        app.play_title(&item, &name, Target::Movie { id: item.id.clone() });
    });
    // `None` while it plays.
    let resume = with!([app, item, film] move || match is_watching(&app, &item) {
        true => None,
        false => Some(film().resume),
    });
    // From the beginning: what was watched is forgotten first.
    let restart = with!([app, item, play] move || {
        let (source, id, play) = (item.source_id, item.id.clone(), play.clone());
        app.act(move |engine| engine.forget_progress(source, Kind::Movie, &id), move |_, _| play());
    });
    let title = row()
        .w_full()
        .items_center()
        .justify_between()
        .child(section_title("Watch"))
        .child(switch_or_none(resume.clone(), move |resume, _| {
            started(resume.flatten()).map(|_| ghost("Start over").on_click(restart.clone()))
        }));
    let images = move || {
        let Details { backdrop, poster, .. } = &film().movie.details;
        (backdrop.clone(), poster.clone())
    };
    let screen = switch(
        move || resume().map(|resume| (resume, images())),
        with!([app, item] move |frame, _| match frame {
            Some((resume, images)) => screen_frame(&app, &item, images, resume, play.clone()),
            None => watched(&app),
        }),
    );
    let rest = column().pt(40.).gap(12.).items_stretch().child(title).child(screen).child(people(&about));
    layout(app, item, about, None, rest)
}

/// Where to go on from, for a film left on the way.
fn started(resume: Option<Resume>) -> Option<Resume> {
    resume.filter(|resume| !resume.completed && resume.position > 0)
}

/// The film behind a play button, in the place where it plays.
fn screen_frame(
    app: &App,
    item: &Item,
    (backdrop, poster): (Option<String>, Option<String>),
    resume: Option<Resume>,
    play: impl Fn() + Clone + 'static,
) -> View {
    let started = started(resume);
    let label = match (started, resume) {
        (Some(resume), _) => format!("Resume at {}", timestamp(resume.position)),
        (None, Some(resume)) if resume.completed => "Watch again".into(),
        _ => "Play".into(),
    };
    let left = started
        .map(|resume| (resume.position as f32 / resume.duration.max(1) as f32, resume.duration - resume.position));
    // A backdrop fills the frame, a poster stands in its middle.
    let (image, fit) = match backdrop {
        Some(backdrop) => (Some(backdrop), ObjectFit::Cover),
        None => (poster.or_else(|| item.image.clone()), ObjectFit::Contain),
    };
    let app = app.clone();
    switch(with!([app] move || picture_size(&app)), move |(width, height), cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, Ease::Out, &over);
        let mark = move || {
            let part = part.get();
            Styles::new().bg(mix(rgba(0x0000_00a6), rgb(PRIMARY), part)).scale(1. + 0.05 * part)
        };
        let white = Shade::fixed(0xffffff);
        let button =
            row().size(64., 64.).rounded(32.).items_center().justify_center().reactive_style(mark).child(icon_filled(
                Icon::Play,
                24.,
                white,
            ));
        let size = (width - 2., height - 2.);
        plain(label.clone())
            .relative()
            .size(width, height)
            .rounded(16.)
            .overflow_hidden()
            .bg(rgb(SHADOW))
            .hover(|s| s.bg(rgb(SHADOW)))
            .border_1()
            .border_color(fade(BORDER, 0.4))
            .shadow(deep_shadow())
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
            .on_event(watch_pointer(over))
            .child(picture(&app, image.as_deref(), fit, size, 15., || row().bg(rgb(SHADOW))))
            .child(
                column()
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(size.0, size.1)
                    .gap(12.)
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x0000_0040))
                    .child(button)
                    .child(text(label.clone()).text_size(14.).font_weight(500).text_color(rgb(white))),
            )
            .when_some(left, |view, (ratio, left)| {
                let left = text(format!("{} left", duration(left.max(0)))).text_size(12.).text_color(rgb(white));
                view.child(
                    column().absolute().left(16.).bottom(14.).gap(8.).child(left).child(bar(ratio, size.0 - 32.)),
                )
            })
            .on_click(play.clone())
    })
}

/// Built on the `first` answer, for what plays to stay; the rest follows the
/// `latest`.
fn series_page(
    app: &App,
    item: &Rc<Item>,
    first: &Rc<Show>,
    latest: &Signal<Load<Show>>,
    offset: &Signal<f32>,
) -> View {
    let show = newest(first, latest);
    let about = with!([show] move || {
        let Series { details, seasons, .. } = &show().series;
        let mut facts: Vec<String> = details.release_date.get(..4).map(str::to_owned).into_iter().collect();
        let seasons = seasons.iter().filter(|season| season.number > 0).count();
        if seasons > 0 {
            facts.push(counted(seasons as u64, "season", "seasons"));
        }
        (details.clone(), facts)
    });
    let name: Rc<str> = non_empty(&first.series.details.name, &item.name).into();
    // Only what it shows, for it to keep the focus when the rest changes.
    let next = with!([item, name, show] move || {
        let show = show();
        let (id, kind) = show.next.as_ref()?;
        let (season, episode) = show.series.episodes().find(|(_, episode)| episode.id == *id)?;
        let what = match kind {
            NextKind::Resume => "Resume",
            NextKind::Next => "Next episode",
            NextKind::Start => "Play",
            NextKind::Rewatch => "Watch again",
        };
        let place = format!("{} - E{:02}", season_name(season.number), episode.number);
        let target = Target::Episode { series_id: item.id.clone(), id: id.clone() };
        let title = format!("{name} {}", episode_label(season.number, episode.number));
        Some((what, place, target, title, show.progress.get(id).copied()))
    });
    let next = switch_or_none(
        next,
        with!([app, item] move |next, _| {
            let (what, place, target, title, resume) = next?;
            let play = with!([app, item] move || app.play_title(&item, &title, target.clone()));
            Some(resume_button(&app, what, &place, resume).on_click(play))
        }),
    );
    // Only what changed is built again: a page being read keeps its focus and
    // its place when its provider answers.
    let seasons = with!([show] move || show().series.seasons.iter().map(|season| season.number).collect::<Vec<_>>());
    let none = switch_or_none(with!([seasons] move || seasons().is_empty()), |none, _| {
        none.then(|| muted("No seasons available.", 14.))
    });
    let parts = keyed(
        seasons,
        with!([app, item, offset] move |number, _| season_part(&app, &item, show.clone(), number, &name, &offset)),
    );
    let list = column().items_stretch().child(none).child(parts.flex_col().w_full().gap(48.).items_stretch());
    let player = switch_or_none(
        with!([app, item] move || is_watching(&app, &item)),
        with!([app] move |on, _| on.then(|| row().pt(40.).child(watched(&app)))),
    );
    let rest = column().items_stretch().child(player).child(people(&about)).child(list.w_full().pt(48.));
    layout(app, item, about, Some(next), rest)
}

/// The episode to go on with, under the poster.
fn resume_button(app: &App, what: &str, place: &str, resume: Option<Resume>) -> View {
    let ratio = resume
        .filter(|r| !r.completed && r.position > 0 && r.duration > 0)
        .map(|r| r.position as f32 / r.duration as f32);
    let view = plain(format!("{what}, {place}"))
        .relative()
        .w_full()
        .px(12.)
        .py(10.)
        .gap(12.)
        .items_center()
        .justify_start()
        .rounded(6.)
        .overflow_hidden()
        .border_1()
        .border_color(fade(BORDER, 0.4))
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(icon(Icon::Play, 16., PRIMARY))
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .items_stretch()
                .child(muted(what, 12.).line_height(16.))
                .child(text(place.to_owned()).text_size(14.).line_height(20.).font_weight(500).truncate()),
        )
        .when_some(ratio, |view, ratio| {
            // As wide as the poster over it, inside the border.
            let line = switch(with!([app] move || poster_width(&app) - 2.), move |width, _| bar(ratio, width).h(2.));
            view.child(row().absolute().left(0.).bottom(0.).child(line))
        });
    tinted(view, fade(RAISED, 0.), fade(RAISED, 0.4))
}

fn season_name(number: i64) -> String {
    if number == 0 { "Specials".into() } else { format!("Season {number}") }
}

/// A season: its title, then its episodes on two columns, only those in sight
/// being built.
fn season_part(
    app: &App,
    item: &Rc<Item>,
    show: impl Fn() -> Rc<Show> + Clone + 'static,
    number: i64,
    name: &Rc<str>,
    offset: &Signal<f32>,
) -> View {
    let ids = with!([show] move || {
        let show = show();
        let episodes = show.episodes(number);
        let seen = |episode: &Episode| show.resume(episode).is_some_and(|resume| resume.completed);
        let all = !episodes.is_empty() && episodes.iter().all(seen);
        (episodes.iter().map(|episode| episode.id.clone()).collect::<Vec<_>>(), all)
    });
    let title = switch_keeping_focus(
        ids,
        with!([app, item] move |(ids, all), _| {
            let count = ids.len();
            let label = if all { "Mark as unwatched" } else { "Mark as watched" };
            row()
                .w_full()
                .pb(12.)
                .items_center()
                .justify_between()
                .border_edges(Insets { bottom: 1., ..Default::default() })
                .border_color(fade(BORDER, 0.5))
                .child(section_title(&season_name(number)))
                .child(
                    row()
                        .gap(12.)
                        .items_center()
                        .child(muted(counted(count as u64, "episode", "episodes"), 12.).font_weight(500))
                        .when(count > 0, |view| {
                            let mark = mark(&app, &item, ids, !all, Some(season_name(number)));
                            view.child(ghost(label).h(24.).px(8.).on_click(mark))
                        }),
                )
        }),
    );
    // Every line of a season is as tall as its fullest.
    let height = with!([show] move || {
        let show = show();
        let episodes = show.episodes(number);
        let plot = episodes.iter().any(|episode| !episode.plot.trim().is_empty());
        let time = episodes.iter().any(|episode| episode.duration > 0 || started(show.resume(episode)).is_some());
        (!episodes.is_empty()).then_some(52. + if plot { 43. } else { 0. } + if time { 22. } else { 0. })
    });
    let list = switch(
        height,
        with!([app, item, name, offset] move |height, _| {
            let Some(height) = height else {
                return muted("No episodes available for this season.", 14.).py(24.);
            };
            let rows = with!([show] move || show().episodes(number).len().div_ceil(2));
            let build = with!([app, item, name, show] move |_: Signal<usize>, at: usize, _: &mut Context| {
                // Each on its own, for the focus to stay on the episode marked.
                let half = |at: usize| {
                    let watched = with!([show] move || {
                        let show = show();
                        show.episodes(number).get(at).map(|episode| (episode.clone(), show.resume(episode)))
                    });
                    let cell = with!([app, item, name] move |watched: Option<Watched>, _: &mut Context| {
                        let cell = watched.map_or_else(div, |watched| episode_cell(&app, &item, number, watched, &name));
                        cell.w_full().h_full()
                    });
                    switch_keeping_focus(watched, cell).flex_grow(1.).flex_basis(0.).min_w(0.).h_full()
                };
                row()
                    .w_full()
                    .h(height)
                    .items_stretch()
                    .border_edges(Insets { bottom: 1., ..Default::default() })
                    .border_color(fade(BORDER, 0.4))
                    .child(half(at * 2))
                    .child(div().w(1.).h_full().bg(fade(BORDER, 0.4)))
                    .child(half(at * 2 + 1))
            });
            virtual_list(offset.clone(), height, 4, rows, |at| at, build).virtualize_in_ancestor().w_full()
        }),
    );
    column().items_stretch().child(title).child(list)
}

/// Marks episodes as watched, or not. A whole `season` can be taken back; for
/// one episode, its button does it.
fn mark(app: &App, item: &Rc<Item>, ids: Vec<String>, watched: bool, season: Option<String>) -> impl Fn() + 'static {
    with!([app, item] move || {
        let (source, series, ids) = (item.source_id, item.id.clone(), ids.clone());
        let work = move |engine: &iptv_core::Engine| {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            engine.mark_episodes(source, &series, &ids, watched)
        };
        match &season {
            Some(season) => {
                let state = if watched { "watched" } else { "unwatched" };
                app.act_undoable(work, format!("{season} marked as {state}"), App::changed);
            }
            None => app.act(work, |app, _| app.changed()),
        }
    })
}

fn episode_cell(app: &App, item: &Rc<Item>, season: i64, (episode, resume): Watched, name: &str) -> View {
    let watched = resume.is_some_and(|resume| resume.completed);
    let started = started(resume);
    let title = format!("{name} {}", episode_label(season, episode.number));
    let target = Target::Episode { series_id: item.id.clone(), id: episode.id.clone() };
    let copy = copy_link(app, item.source_id, target.clone(), fade(MUTED, 0.4));
    let play = with!([app, item] move || app.play_title(&item, &title, target.clone()));
    let heading = match episode.title.trim() {
        "" => format!("Episode {}", episode.number),
        title => title.to_owned(),
    };
    let times = [
        (episode.duration > 0).then(|| duration(episode.duration)),
        started.map(|resume| format!("stopped at {}", timestamp(resume.position))),
    ];
    let times = times.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let ratio = started.filter(|r| r.duration > 0).map(|r| r.position as f32 / r.duration as f32);
    let label = if watched { "Mark as unwatched" } else { "Mark as watched" };
    let check = icon_plain(Icon::Check, 16.).text_color(if watched { rgb(PRIMARY) } else { fade(MUTED, 0.4) });
    let check = plain(label).size(32., 32.).shrink_0().rounded(6.).items_center().justify_center().child(check);
    let check = tinted(check, fade(RAISED, 0.), fade(RAISED, 0.5))
        .on_click(mark(app, item, vec![episode.id.clone()], !watched, None))
        .tooltip(label);
    let plot = episode.plot.trim().to_owned();
    let words = column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .items_stretch()
        .child(text(heading.clone()).text_size(14.).line_height(19.25).font_weight(500).truncate())
        .when(!plot.is_empty(), |view| {
            view.child(muted(plot, 12.).line_height(19.5).text_wrap(true).line_clamp(2).pt(4.))
        })
        .when(!times.is_empty(), |view| {
            view.child(
                row()
                    .pt(6.)
                    .gap(4.)
                    .items_center()
                    .child(icon(Icon::Clock, 12., MUTED))
                    .child(muted(times, 11.2).line_height(16.).font_weight(500))
                    .when_some(ratio, |view, ratio| view.child(row().pl(8.).child(bar(ratio, 80.).h(2.)))),
            )
        });
    let number = text(format!("{:02}", episode.number)).pt(2.).shrink_0().text_size(12.).font_weight(500);
    let view = row()
        .p(16.)
        .gap(14.)
        .items_start()
        .cursor(Cursor::Pointer)
        .role(zgx::semantics::Role::Button)
        .accessible_label(format!("Play {heading}"))
        .child(number.letter_spacing(0.6).text_color(fade(MUTED, 0.7)))
        .child(words)
        .child(row().shrink_0().child(copy).child(check));
    tinted(view, fade(RAISED, 0.), fade(RAISED, 0.4)).on_click(play)
}
