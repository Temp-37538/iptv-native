//! The favourites and what to watch later, from every source.
use super::{
    cards::{kind_icon, open},
    parts::*,
};
use crate::{
    app::{App, Load, Route, key},
    clock,
    media::picture,
    ui::{rgb, *},
    with,
};
use iptv_core::{Engine, Item, Kind, Listed};
use std::{rc::Rc, time::Duration};
use zgx::compose::prelude::*;
use zgx_components::{Toast, Toaster};

/// Which of the two lists is shown.
#[derive(Clone, Copy, PartialEq)]
pub enum List {
    Favorites,
    WatchLater,
}

impl List {
    pub fn title(self) -> &'static str {
        match self {
            List::Favorites => "Favoris",
            List::WatchLater => "À regarder plus tard",
        }
    }

    pub fn route(self) -> Route {
        match self {
            List::Favorites => Route::Favorites,
            List::WatchLater => Route::WatchLater,
        }
    }

    pub fn read(self, engine: &Engine) -> Result<Vec<Listed>, iptv_core::Error> {
        match self {
            List::Favorites => engine.favorites(),
            List::WatchLater => engine.watch_later(),
        }
    }

    fn toggle(self, app: &App, item: &Item) {
        match self {
            List::Favorites => app.toggle_favorite(&key(item)),
            List::WatchLater => app.toggle_watch_later(&key(item)),
        }
    }
}

pub fn screen(app: &App, favorites: bool, cx: &mut Context) -> View {
    let list = if favorites { List::Favorites } else { List::WatchLater };
    let answer = app.watch(
        cx,
        with!([app] move || {
            app.version.get();
            move |engine: &Engine| list.read(engine)
        }),
    );
    let about = with!([answer] move || match answer.get() {
        Load::Ready(entries) => counted(entries.len() as u64, "élément", "éléments"),
        _ => String::new(),
    });
    let nothing = switch_or_none(
        with!([answer] move || matches!(answer.get(), Load::Ready(entries) if entries.is_empty())),
        move |none, _| none.then(|| nothing(list)),
    );
    let lines = loaded(
        answer,
        with!([app] move |entries: Rc<Vec<Listed>>, _| {
            if entries.is_empty() {
                return row();
            }
            let lines = entries.iter().flat_map(|entry| [line(&app, list, entry), divider()]);
            column().w_full().items_stretch().child(divider()).children(lines.collect::<Vec<_>>())
        }),
    );
    let content = column().gap(24.).items_stretch().child(page_header(list.title(), text_signal(about))).child(lines);
    div()
        .relative()
        .flex_col()
        .w_full()
        .h_full()
        .items_stretch()
        .child(nothing.absolute().left(0.).top(0.).w_full().h_full())
        .child(narrow_page(cx.state(0.), content))
}

/// Said in the middle of the whole page, its title aside.
fn nothing(list: List) -> View {
    let message = match list {
        List::Favorites => {
            empty(Icon::Heart, "Aucun favori", "Le cœur d'un film, d'une série ou d'une chaîne l'ajoute ici.")
        }
        List::WatchLater => {
            empty(Icon::Clock, "Rien de prévu", "L'horloge d'une chaîne, d'un film ou d'une série l'ajoute ici.")
        }
    };
    column().w_full().h_full().justify_center().child(message)
}

/// A poster for a film or a series, a square logo for a channel.
fn thumbnail(app: &App, item: &Item) -> View {
    let missing = {
        let symbol = kind_icon(item.kind);
        move || row().items_center().justify_center().child(icon(symbol, 16., FAINT))
    };
    let (height, fit, size) = match item.kind {
        Kind::Live => (40., ObjectFit::Contain, (28., 28.)),
        _ => (60., ObjectFit::Cover, (40., 60.)),
    };
    row()
        .size(40., height)
        .shrink_0()
        .rounded(4.)
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(fade(RAISED, 0.6))
        .child(picture(app, item.image.as_deref(), fit, size, 0., missing))
}

pub fn line(app: &App, list: List, entry: &Listed) -> View {
    let item = Rc::new(entry.item.clone());
    let available = entry.available;
    let kind = match item.kind {
        Kind::Live => "Chaîne",
        Kind::Movie => "Film",
        Kind::Series => "Série",
    };
    let added = clock::date(entry.saved_at).map(|day| format!("Ajouté le {day}"));
    // Only worth saying when there are several.
    let source = app.sources.with_untracked(|all| {
        let source = all.iter().find(|source| source.id == item.source_id);
        source.filter(|_| all.len() > 1).map(|source| source.name.clone())
    });
    let gone = (!available).then(|| "Retiré par le fournisseur".to_owned());
    let about = [Some(kind.to_owned()), added, source, gone].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let remove = with!([app, item] move || {
        list.toggle(&app, &item);
        let undo = with!([app, item] move || list.toggle(&app, &item));
        let toast = Toast::new(format!("{} retiré de la liste", item.name))
            .duration(Duration::from_secs(6))
            .action("Annuler", undo);
        Toaster::of(&app.runtime).show(toast);
    });
    row()
        .w_full()
        .py(12.)
        .gap(16.)
        .items_center()
        .child(
            row()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(16.)
                .items_center()
                .when(available, |view| {
                    view.cursor(Cursor::Pointer)
                        .role(zgx::semantics::Role::Button)
                        .accessible_label(item.name.clone())
                        .hover(|s| s.text_color(rgb(PRIMARY)))
                        .on_click(with!([app, item] move || open(&app, &item)))
                })
                .when(!available, |view| view.opacity(0.45))
                .child(thumbnail(app, &item))
                .child(
                    column()
                        .flex_grow(1.)
                        .flex_basis(0.)
                        .min_w(0.)
                        .gap(2.)
                        .items_stretch()
                        .child(text(item.name.clone()).text_size(15.).font_weight(500).truncate())
                        .child(muted(about, 12.).truncate()),
                ),
        )
        .child(ghost_icon(Icon::Trash, 32., "Retirer").on_click(remove))
}
