//! The sources, playback, the adult lock and the hidden categories.
use super::{
    cards::{content_width, kind_name},
    home::subscription,
    parts::*,
};
use crate::{
    app::{App, Load, Peek, Route, Spot},
    clock,
    ui::{rgb, *},
    with,
};
use iptv_core::{Category, Kind, Source, SourceType};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal};

/// What sets a part apart from the next.
const BETWEEN_PARTS: f32 = 72.;

pub fn screen(app: &App, cx: &mut Context) -> View {
    let list = hidden_categories(app, cx);
    let sources = keyed(
        with!([app] move || app.sources.with(|all| all.iter().cloned().map(ById).collect())),
        with!([app] move |ById(source), _| source_card(&app, source)),
    )
    .flex_col()
    .w_full()
    .items_stretch();
    let add = outline(Icon::Plus, "Add playlist").on_click(with!([app] move || app.go(Route::AddSource(None))));
    let half = |content: View| {
        content.reactive_style(with!([app] move || match in_two(&app) {
            true => Styles::new().flex_grow(1.).flex_basis(0.).min_w(0.),
            false => Styles::new().w_full(),
        }))
    };
    let sources = column().w_full().gap(16.).items_stretch().child(sources).child(row().child(add));
    let parts = div()
        .child(half(part("Playlists", sources)))
        .child(half(
            column()
                .gap(BETWEEN_PARTS)
                .items_stretch()
                .child(part("Playback", playback(app)))
                .child(part("Content", hidden(app, list.clone()))),
        ))
        .reactive_style(with!([app] move || match in_two(&app) {
            true => Styles::new().w_full().flex_row().items_start().gap(120.),
            false => Styles::new().w_full().max_w(820.).flex_col().items_stretch().gap(BETWEEN_PARTS),
        }));
    let content = column().gap(56.).items_start().child(page_title("Settings")).child(parts);
    page_to_come(app, move || !list.with(Load::waits), app.offset(Spot::Settings), content)
}

/// The parts are side by side where one column would leave half the window
/// empty.
fn in_two(app: &App) -> bool {
    content_width(app) >= 1240.
}

/// A source as a key, whole: a new name or date makes a new card.
#[derive(Clone, PartialEq, Eq)]
struct ById(Source);
impl std::hash::Hash for ById {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}

fn part(title: &str, content: View) -> View {
    column().w_full().gap(24.).items_stretch().child(section_title(title)).child(content)
}

fn block() -> View {
    column().w_full().gap(32.).items_stretch()
}

fn source_card(app: &App, source: Source) -> View {
    let id = source.id;
    app.check_account(id);
    let kind = if source.source_type == SourceType::Xtream { "Xtream account" } else { "M3U playlist" };
    let synced = match source.synced_at.and_then(clock::date) {
        Some(day) => format!("catalog from {day} at {}", clock::hour(source.synced_at.unwrap_or_default())),
        None => "catalog not downloaded yet".into(),
    };
    let status = text_signal(with!([app] move || match app.account(id) {
        Load::Ready(account) => match account.as_ref() {
            Some(account) => {
                let limit = account.max_connections.map(|most| match most {
                    1 => " · 1 screen at a time".to_owned(),
                    _ => format!(" · {most} screens at a time"),
                });
                format!("{}{}", subscription(account), limit.unwrap_or_default())
            }
            None => String::new(),
        },
        Load::Wait => "Checking the account".into(),
        Load::Failed(error) => error,
    }));
    let remove = coded_button(Icon::Trash, "Delete", DANGER).on_click(with!([app, source] move || {
        app.deleting.set(Some(source.clone()));
    }));
    column().w_full().items_stretch().child(divider()).child(
        row()
            .w_full()
            .py(20.)
            .gap(14.)
            .items_center()
            .child(
                column()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_w(0.)
                    .gap(4.)
                    .items_stretch()
                    .child(text(source.name.clone()).font_weight(600).text_size(15.).truncate())
                    .child(muted(format!("{kind} · {synced}"), 13.).text_wrap(true))
                    .child(status.text_size(13.).text_color(rgb(MUTED)).text_wrap(true)),
            )
            .child(
                row()
                    .gap(8.)
                    .items_center()
                    .shrink_0()
                    .child(coded_button(Icon::Pencil, "Edit", PRIMARY).on_click(with!([app, source] move || {
                        app.editing.set(Some(source.clone()));
                    })))
                    .child(
                        coded_button(Icon::Refresh, "Refresh catalog", REFRESH)
                            .on_click(with!([app] move || app.sync(id))),
                    )
                    .child(remove),
            ),
    )
}

/// A box to tick, with what it does: the whole line takes the click.
fn toggle(title: &str, about: &str, on: impl Fn() -> bool + 'static, change: impl Fn() + 'static) -> View {
    plain(title.to_owned())
        .role(zgx::semantics::Role::CheckBox)
        .w_full()
        .gap(24.)
        .items_center()
        .justify_start()
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(3.)
                .items_start()
                .child(text(title.to_owned()).font_weight(500))
                .child(muted(about, 13.).text_wrap(true)),
        )
        .child(tick_box(on))
        .on_click(change)
}

fn playback(app: &App) -> View {
    toggle(
        "Auto next",
        "The next episode starts when the previous one ends.",
        with!([app] move || app.settings.with(|settings| settings.auto_next)),
        with!([app] move || app.change_settings(|settings| settings.auto_next = !settings.auto_next)),
    )
}

type Hidden = Signal<Load<Vec<(Kind, Category)>>>;

fn hidden_categories(app: &App, cx: &mut Context) -> Hidden {
    app.watch(cx, with!([app] move || {
        app.version.get();
        let source = app.source.get();
        move |engine: &iptv_core::Engine| {
            let mut all = Vec::new();
            if let Some(source) = source {
                for kind in [Kind::Live, Kind::Movie, Kind::Series] {
                    all.extend(engine.hidden_categories(source, kind)?.into_iter().map(|category| (kind, category)));
                }
            }
            Ok(all)
        }
    }))
}

fn hidden(app: &App, list: Hidden) -> View {
    let lock = toggle(
        "Adult lock",
        "Removes adult categories everywhere, search included. A code turns it off.",
        with!([app] move || app.settings.with(|settings| settings.adult_lock)),
        with!([app] move || app.toggle_adult_lock()),
    );
    let lines = loaded(
        list,
        with!([app] move |list: Rc<Vec<(Kind, Category)>>, _| {
            if list.is_empty() {
                return muted("No hidden categories.", 13.);
            }
            column().w_full().gap(4.).items_stretch().children(
                list.iter()
                    .map(|(kind, category)| {
                        let (kind, id) = (*kind, category.id.clone());
                        let show = with!([app] move || {
                            let Some(source) = app.source.get_untracked() else { return };
                            let id = id.clone();
                            app.act(move |engine| engine.hide_category(source, kind, &id, false), |app, ()| app.reload());
                        });
                        row()
                            .w_full()
                            .gap(12.)
                            .items_center()
                            .child(text(category.name.clone()).truncate().flex_grow(1.).flex_basis(0.))
                            .child(muted(kind_name(kind), 12.))
                            .child(ghost("Show").on_click(show))
                    })
                    .collect::<Vec<_>>(),
            )
        }),
    );
    block()
        .child(lock)
        .child(divider())
        .child(column().gap(12.).items_stretch().child(text("Hidden categories").font_weight(500)).child(lines))
}
