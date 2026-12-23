//! The sources, playback, the adult lock and the hidden categories.
use super::{
    cards::{content_width, kind_name},
    home::subscription,
    parts::*,
};
use crate::{
    app::{App, Peek, Route},
    clock,
    ui::{rgb, *},
    with,
};
use iptv_core::{Category, Kind, Source, SourceType, Theme};
use std::{rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal};

pub fn screen(app: &App, cx: &mut Context) -> View {
    let sources = keyed(
        with!([app] move || app.sources.with(|all| all.iter().cloned().map(ById).collect())),
        with!([app] move |ById(source), _| source_card(&app, source)),
    )
    .flex_col()
    .w_full()
    .items_stretch();
    let add = outline(Icon::Plus, "Add playlist").on_click(with!([app] move || app.go(Route::AddSource(None))));
    let half = |first: View, second: View| {
        column().gap(40.).items_stretch().child(first).child(second).reactive_style(with!([app] move || {
            match in_two(&app) {
                true => Styles::new().flex_grow(1.).flex_basis(0.).min_w(0.),
                false => Styles::new().w_full(),
            }
        }))
    };
    let sources = column().w_full().gap(16.).items_stretch().child(sources).child(row().child(add));
    let parts = div()
        .child(half(part("Appearance", appearance(app)), part("Playlists", sources)))
        .child(half(part("Playback", playback(app, cx)), part("Content", hidden(app, cx))))
        .reactive_style(with!([app] move || match in_two(&app) {
            true => Styles::new().w_full().flex_row().items_start().gap(80.),
            false => Styles::new().w_full().max_w(820.).flex_col().items_stretch().gap(40.),
        }));
    page(cx.state(0.), column().gap(40.).items_start().child(page_title("Settings")).child(parts))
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
    column().w_full().gap(16.).items_stretch().child(section_title(title)).child(content)
}

fn block() -> View {
    column().w_full().gap(20.).items_stretch()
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
        crate::app::Load::Ready(account) => match account.as_ref() {
            Some(account) => {
                let limit = account.max_connections.map(|most| match most {
                    1 => " · 1 screen at a time".to_owned(),
                    _ => format!(" · {most} screens at a time"),
                });
                format!("{}{}", subscription(account), limit.unwrap_or_default())
            }
            None => String::new(),
        },
        crate::app::Load::Wait => "Checking the account".into(),
        crate::app::Load::Failed(error) => error,
    }));
    let remove = icon_button(Icon::Trash, "Delete").on_click(with!([app, source] move || {
        app.deleting.set(Some(source.clone()));
    }));
    column().w_full().items_stretch().child(divider()).child(
        row()
            .w_full()
            .py(16.)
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
                    .gap(2.)
                    .items_center()
                    .shrink_0()
                    .child(icon_button(Icon::Refresh, "Refresh catalog").on_click(with!([app] move || app.sync(id))))
                    .child(icon_button(Icon::Pencil, "Edit").on_click(with!([app, source] move || {
                        app.editing.set(Some(source.clone()));
                    })))
                    .child(remove),
            ),
    )
}

/// A box to tick, with what it does: the whole line takes the click.
fn toggle(title: &str, about: &str, on: Signal<bool>) -> View {
    let state = on.clone();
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
        .child(tick_box(move || state.get()))
        .on_click(move || {
            on.update(|on| *on = !*on);
        })
}

fn appearance(app: &App) -> View {
    let theme = |label: &str, theme: Theme| {
        choice(label, with!([app] move || app.settings.with(|settings| settings.theme == theme)))
            .on_click(with!([app] move || app.change_settings(move |settings| settings.theme = theme, false)))
    };
    block().child(
        row()
            .w_full()
            .gap(8.)
            .items_center()
            .child(text("Theme").font_weight(500).flex_grow(1.).flex_basis(0.))
            .child(theme("Dark", Theme::Dark))
            .child(theme("Light", Theme::Light)),
    )
}

fn playback(app: &App, cx: &mut Context) -> View {
    let now = app.settings.get_untracked();
    let volume = cx.state(now.volume as f32);
    let auto_next = cx.state(now.auto_next);
    let tasks = cx.tasks();
    let effect = app.runtime.effect(with!([app, volume, auto_next] move || {
        let (level, next) = (volume.get(), auto_next.get());
        // Saved once the slider rests.
        let (app, volume) = (app.clone(), volume.clone());
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(250)).await;
            let same = app.settings.with_untracked(|s| s.volume as f32 == level && s.auto_next == next);
            if volume.get_untracked() == level && !same {
                app.change_settings(move |s| (s.volume, s.auto_next) = (level.round().into(), next), false);
            }
        });
    }));
    cx.retain(effect);
    block()
        .child(
            row()
                .w_full()
                .gap(24.)
                .items_center()
                .child(text("Starting volume").font_weight(500).flex_grow(1.).flex_basis(0.))
                .child(bare_slider("Volume", volume.clone()).w(220.))
                .child(text_signal(move || format!("{:.0}%", volume.get())).text_color(rgb(MUTED)).w(48.)),
        )
        .child(toggle("Auto next", "The next episode starts when the previous one ends.", auto_next))
}

/// zgx's slider without the box around it.
fn bare_slider(label: &str, value: Signal<f32>) -> View {
    slider(label, value, 0. ..=100.).h(20.).p(0.).bg(rgba(0)).border(0.).cursor(Cursor::Pointer)
}

fn hidden(app: &App, cx: &mut Context) -> View {
    let lock = cx.state(app.settings.with_untracked(|settings| settings.adult_lock));
    let effect = app.runtime.effect(with!([app, lock] move || {
        let on = lock.get();
        if app.settings.with_untracked(|settings| settings.adult_lock) != on {
            app.change_settings(move |settings| settings.adult_lock = on, true);
        }
    }));
    cx.retain(effect);
    let list = app.watch(cx, with!([app] move || {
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
    }));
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
        .child(toggle("Adult lock", "Removes adult categories everywhere, search included.", lock))
        .child(divider())
        .child(text("Hidden categories").font_weight(500))
        .child(lines)
}
