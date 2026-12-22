//! The home page: what was started, and the sources.
use super::{
    cards::{content_width, kind_name, placeholder},
    parts::*,
};
use crate::{
    app::{App, Load, Route},
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Continue, Item, Kind, SourceType, Target, playback, time::now_ms};
use std::rc::Rc;
use zgx::{canvas::GradientStop, compose::prelude::*, reactive::Signal};

const CARD_GAP: f32 = 16.;

pub fn screen(app: &App) -> View {
    switch(
        with!([app] move || app.sources.with(Vec::is_empty)),
        with!([app] move |none, cx| if none { welcome(&app, cx) } else { library(&app, cx) }),
    )
    .flex_col()
    .items_stretch()
    .w_full()
    .h_full()
}

/// Nothing yet: the first source to add.
fn welcome(app: &App, cx: &mut Context) -> View {
    let about = "Ajoutez une source Xtream ou M3U pour regarder vos chaînes, vos films et vos séries. Vous pourrez en ajouter d'autres ensuite.";
    let content = column()
        .max_w(576.)
        .pt(24.)
        .items_start()
        .child(page_title("Bienvenue"))
        .child(muted(about, 16.).pt(12.).line_height(28.).text_wrap(true))
        .child(
            primary(Some(Icon::Plus), "Ajouter une source")
                .mt(24.)
                .on_click(with!([app] move || app.go(Route::AddSource(None)))),
        );
    page(cx.state(0.), content)
}

fn library(app: &App, cx: &mut Context) -> View {
    let quick = |symbol: Icon, label: &'static str, route: Route| {
        secondary(Some(symbol), label)
            .h(36.)
            .px(14.)
            .bg(rgb(BACKGROUND))
            .border_color(fade(BORDER, 0.8))
            .on_click(with!([app] move || app.go(route.clone())))
    };
    let started = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            |engine: &iptv_core::Engine| engine.continue_watching(20)
        }),
    );
    let about = with!([started] move || match started.get() {
        Load::Ready(list) if !list.is_empty() => "Reprenez où vous en étiez, ou ouvrez une de vos playlists.",
        _ => "Ouvrez une de vos playlists pour commencer.",
    });
    let rail_offset = cx.state(0.);
    let content = column()
        .items_stretch()
        .child(
            column()
                .pb(40.)
                .child(page_title("Bon retour"))
                .child(text_signal(move || about().to_owned()).text_size(16.).text_color(rgb(MUTED)).pt(8.))
                .child(
                    row()
                        .pt(20.)
                        .gap(8.)
                        .flex_wrap()
                        .child(quick(Icon::Search, "Recherche", Route::Search))
                        .child(quick(Icon::Heart, "Favoris", Route::Favorites))
                        .child(quick(Icon::Bookmark, "À regarder plus tard", Route::WatchLater)),
                ),
        )
        .child(
            switch_or_none(
                move || started.get(),
                with!([app] move |started: Load<Vec<Continue>>, _| match started {
                    Load::Ready(list) if !list.is_empty() => Some(rail(&app, list, rail_offset.clone()).pb(40.)),
                    _ => None,
                }),
            )
            .w_full()
            .items_stretch(),
        )
        .child(playlists(app));
    narrow_page(cx.state(0.), content)
}

/// Posters are a little narrower in a narrow window.
fn card_width(app: &App) -> f32 {
    if app.viewport.get().0 >= 1024. { 176. } else { 160. }
}

fn rail(app: &App, list: Rc<Vec<Continue>>, offset: Signal<f32>) -> View {
    let count = list.len() as f32;
    let shown = with!([app] move || content_width(&app).min(NARROW));
    let last = with!([app, shown] move || {
        (count * (card_width(&app) + CARD_GAP) - CARD_GAP - shown()).max(0.)
    });
    let arrow = |forward: bool| {
        let (symbol, label) =
            if forward { (Icon::ChevronRight, "Suivants") } else { (Icon::ChevronLeft, "Précédents") };
        let useful = with!([offset, last] move || match forward {
            true => offset.get() < last() - 4.,
            false => offset.get() > 4.,
        });
        let step = with!([offset, last, shown] move || {
            let by = shown() * if forward { 0.85 } else { -0.85 };
            let end = last();
            offset.update(|at| *at = (*at + by).clamp(0., end));
        });
        let side = with!([app] move || {
            // In the middle of the posters, not of the names under them.
            let place = Styles::new().absolute().top(card_width(&app) * 0.75 - 18.);
            if forward { place.right(4.) } else { place.left(4.) }
        });
        switch_or_none(useful, move |useful, _| {
            useful.then(|| {
                icon_button(symbol, label)
                    .size(36., 36.)
                    .rounded(18.)
                    .bg(fade(BACKGROUND, 0.9))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .reactive_style(side.clone())
                    .on_click(step.clone())
            })
        })
    };
    let (previous, next) = (arrow(false), arrow(true));
    let cards = switch(
        with!([app] move || card_width(&app)),
        with!([app] move |width, _| {
            row().gap(CARD_GAP).items_start().children(list.iter().map(|entry| card(&app, entry, width)).collect::<Vec<_>>())
        }),
    );
    column()
        .gap(16.)
        .items_stretch()
        .child(section_title("Continuer à regarder"))
        .child(div().relative().w_full().child(scroll_x(offset).w_full().child(cards)).child(previous).child(next))
}

fn card(app: &App, entry: &Continue, width: f32) -> View {
    let height = width * 1.5;
    let item = Rc::new(Item {
        source_id: entry.source_id,
        kind: entry.kind,
        id: entry.id.clone(),
        name: entry.name.clone(),
        image: entry.image.clone(),
        number: None,
        added: None,
        rating: None,
        archive_days: 0,
    });
    let label = entry.episode.as_ref().map(|(_, label)| label.clone());
    let (target, name) = match &entry.episode {
        Some((id, label)) => {
            (Target::Episode { series_id: entry.id.clone(), id: id.clone() }, format!("{} {label}", entry.name))
        }
        None => (Target::Movie { id: entry.id.clone() }, entry.name.clone()),
    };
    let left = match (entry.position, entry.duration) {
        (0, _) => Some("À suivre".to_owned()),
        (position, length) if length > position => Some(format!("{} restantes", duration(length - position))),
        _ => None,
    };
    // Only worth saying when there are several.
    let source = app.sources.with_untracked(|all| {
        let source = all.iter().find(|source| source.id == entry.source_id);
        source.filter(|_| all.len() > 1).map(|source| source.name.clone())
    });
    let kind = label.unwrap_or_else(|| "Film".into());
    let line = [Some(kind), left, source].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let play = with!([app, item] move || app.play(item.source_id, &name, target.clone()));
    let forget = with!([app, item] move || {
        let (source_id, kind, id) = crate::app::key(&item);
        app.act(move |engine| engine.forget_progress(source_id, kind, &id), |app, ()| app.progress_changed());
    });
    let ratio = if entry.duration > 0 { entry.position as f32 / entry.duration as f32 } else { 0. };
    component(with!([app] move |cx| {
        let over = cx.state(false);
        let shade = [
            GradientStop { offset: 0., color: rgba(0) },
            GradientStop { offset: 1., color: rgba(0x0000_00b3) },
        ];
        let play_mark = switch_or_none(with!([over] move || over.get()), |over, _| {
            over.then(|| {
                row()
                    .size(48., 48.)
                    .rounded(24.)
                    .items_center()
                    .justify_center()
                    .bg(fade(BACKGROUND, 0.9))
                    .child(icon_filled(Icon::Play, 20., TEXT))
            })
        });
        let poster = div()
            .relative()
            .size(width, height)
            .rounded(12.)
            .overflow_hidden()
            .border_1()
            .border_color(fade(BORDER, 0.5))
            .child(picture(
                &app,
                item.image.as_deref(),
                ObjectFit::Cover,
                (width - 2., height - 2.),
                11.,
                placeholder(Icon::Play, 32.),
            ))
            .child(
                div()
                    .absolute()
                    .left(0.)
                    .bottom(0.)
                    .w(width - 2.)
                    .h((height / 3.).round())
                    .bg_gradient(std::f32::consts::FRAC_PI_2, shade),
            )
            .child(
                plain(format!("Lire {}", item.name))
                    .absolute()
                    .left(0.)
                    .top(0.)
                    .size(width - 2., height - 2.)
                    .items_center()
                    .justify_center()
                    .child(play_mark)
                    .on_click(play),
            )
            .child(row().absolute().left(8.).bottom(8.).child(bar(ratio, width - 18.)))
            .child(switch_or_none(with!([over] move || over.get()), move |over, _| {
                over.then(|| {
                    icon_button(Icon::X, "Retirer de la liste")
                        .absolute()
                        .top(8.)
                        .right(8.)
                        .size(32., 32.)
                        .bg(fade(BACKGROUND, 0.85))
                        .on_click(forget.clone())
                })
            }));
        column()
            .w(width)
            .shrink_0()
            .gap(8.)
            .on_event(watch_pointer(over))
            .child(poster)
            .child(
                column()
                    .w_full()
                    .gap(2.)
                    .cursor(Cursor::Pointer)
                    .child(
                        text(item.name.clone())
                            .w_full()
                            .font_weight(500)
                            .line_height(19.25)
                            .text_wrap(true)
                            .line_clamp(2),
                    )
                    .child(muted(line, 12.).w_full().truncate())
                    .on_click(with!([app, item] move || app.go(Route::Title(item.clone())))),
            )
    }))
}

/// Every source, on a line each.
fn playlists(app: &App) -> View {
    let count = app.sources.clone();
    let add = outline(Icon::Plus, "Ajouter une source").on_click(with!([app] move || app.go(Route::AddSource(None))));
    let title = column().gap(2.).child(section_title("Vos playlists")).child(
        text_signal(move || counted(count.with(Vec::len) as u64, "source", "sources"))
            .text_size(14.)
            .text_color(rgb(MUTED)),
    );
    let lines = keyed(
        // A new name or a new date makes a new line.
        with!([app] move || {
            app.sources.with(|all| all.iter().map(|s| (s.id, s.name.clone(), s.source_type == SourceType::M3u)).collect())
        }),
        with!([app] move |(id, name, m3u): (i64, String, bool), cx| {
            column().w_full().items_stretch().child(playlist(&app, id, &name, m3u, cx)).child(divider())
        }),
    );
    column()
        .w_full()
        .items_stretch()
        .child(row().w_full().pb(16.).items_end().justify_between().child(title).child(add))
        .child(divider())
        .child(lines.flex_col().w_full().items_stretch())
}

fn playlist(app: &App, id: i64, name: &str, m3u: bool, cx: &mut Context) -> View {
    let account = app.watch(cx, move || move |engine: &iptv_core::Engine| engine.account(id));
    let kind = if m3u { "M3U" } else { "Xtream" };
    let status = text_signal(move || match account.get() {
        Load::Ready(account) => match account.as_ref() {
            Some(account) => format!("{kind} · {}", subscription(account)),
            None => kind.to_owned(),
        },
        Load::Wait => kind.to_owned(),
        Load::Failed(_) => format!("{kind} · Statut indisponible"),
    });
    let part = |kind: Kind| {
        ghost(kind_name(kind)).on_click(with!([app] move || {
            app.select_source(id);
            app.go(Route::Browse(kind));
        }))
    };
    // Asked twice: the favourites and the progress go too.
    let sure = cx.state(false);
    let parts = [Kind::Live, Kind::Movie, Kind::Series].map(part);
    let actions = row().gap(4.).items_center().children(parts).child(more_menu(app, id, sure.clone(), cx));
    let confirm = row()
        .gap(8.)
        .items_center()
        .child(secondary(None, "Garder").h(32.).on_click(with!([sure] move || { sure.set(false); })))
        .child(danger("Supprimer, favoris compris").h(32.).on_click(with!([app] move || app.remove_source(id))));
    // Both stay built: the menu closes in the one it hides.
    let shown_when =
        |wanted: bool| with!([sure] move || if sure.get() == wanted { Styles::new() } else { Styles::new().hidden() });
    row()
        .w_full()
        .py(16.)
        .gap(24.)
        .items_center()
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(2.)
                .items_stretch()
                .cursor(Cursor::Pointer)
                .role(zgx::semantics::Role::Button)
                .accessible_label(name.to_owned())
                .hover(|s| s.text_color(rgb(PRIMARY)))
                .child(text(name.to_owned()).text_size(16.).font_weight(600).letter_spacing(-0.4).truncate())
                .child(status.text_size(14.).text_color(rgb(MUTED)).truncate())
                .on_click(with!([app] move || {
                    app.select_source(id);
                    app.go(Route::Browse(Kind::Live));
                })),
        )
        .child(actions.reactive_style(shown_when(false)))
        .child(confirm.reactive_style(shown_when(true)))
}

fn more_menu(app: &App, id: i64, sure: Signal<bool>, cx: &mut Context) -> View {
    let entry = |label: &'static str, color: Shade| {
        menu_item(label)
            .h(32.)
            .px(8.)
            .items_center()
            .rounded(4.)
            .hover(|s| s.bg(rgb(RAISED)))
            .child(text(label).text_size(14.).text_color(rgb(color)))
    };
    let edit = with!([app] move || {
        let source = app.sources.with_untracked(|all| all.iter().find(|source| source.id == id).cloned());
        app.editing.set(source);
    });
    menu("Plus d'actions", cx.state(false), ghost_icon(Icon::Ellipsis, 32., "Plus d'actions"))
        .w(200.)
        .p(4.)
        .rounded(6.)
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .child(entry("Modifier", TEXT).on_click(edit))
        .child(entry("Mettre à jour le catalogue", TEXT).on_click(with!([app] move || app.sync(id))))
        .child(div().w_full().h(1.).my(4.).bg(rgb(BORDER)))
        .child(entry("Supprimer", DANGER).on_click(move || {
            sure.set(true);
        }))
}

pub fn subscription(account: &iptv_core::Account) -> String {
    let until = account.expires_at.and_then(crate::clock::date);
    match playback::subscription(account, now_ms() / 1000) {
        playback::Subscription::Active => match until {
            Some(until) => format!("Abonnement actif jusqu'au {until}"),
            None => "Abonnement actif".into(),
        },
        playback::Subscription::EndsIn(0) => "Abonnement terminé aujourd'hui".into(),
        playback::Subscription::EndsIn(1) => "Abonnement terminé demain".into(),
        playback::Subscription::EndsIn(days) => format!("Abonnement terminé dans {days} jours"),
        playback::Subscription::Expired => "Abonnement expiré".into(),
        playback::Subscription::Blocked => "Compte bloqué par le fournisseur".into(),
    }
}
