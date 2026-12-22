//! Channels: the categories, the list, and the one chosen with its guide.
use super::{
    browse::{categories, header, nothing},
    cards::channel_list,
};
use crate::{
    app::{App, key},
    clock::hour,
    media::picture,
    ui::*,
    with,
};
use iptv_core::{Item, Kind, Programme, Target, time::now_ms};
use std::rc::Rc;
use zgx::compose::prelude::*;

const PANEL_WIDTH: f32 = 330.;

pub fn screen(app: &App, cx: &mut Context) -> View {
    let shelf = app.shelf(Kind::Live);
    app.more(&shelf);
    let list = switch(
        with!([shelf] move || (shelf.loaded.get(), shelf.error.get(), shelf.items.with(Vec::is_empty))),
        with!([app, shelf] move |(loaded, error, none), _| match (loaded, error, none) {
            (false, ..) => waiting(),
            (true, Some(error), true) => empty(Icon::Alert, "Ça n'a pas marché", &error),
            (true, None, true) => nothing(&app, Kind::Live),
            _ => channel_list(
                &app,
                shelf.items.clone(),
                shelf.offset.clone(),
                with!([app, shelf] move || app.more(&shelf)),
            ),
        }),
    )
    .flex_col()
    .items_stretch()
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.);
    row()
        .w_full()
        .h_full()
        .px(24.)
        .pt(24.)
        .gap(28.)
        .items_stretch()
        // A narrow window keeps the channels rather than the categories.
        .child(categories(app, &shelf, cx).reactive_style(with!([app] move || {
            let narrow = app.viewport.get().0 < 1160. && app.channel.with(Option::is_some);
            if narrow { Styles::new().hidden() } else { Styles::new() }
        })))
        .child(
            column()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_w(0.)
                .gap(14.)
                .items_stretch()
                .child(header(app, &shelf, cx))
                .child(list),
        )
        .child(switch_or_none(
            with!([app] move || app.channel.get().map(ByName)),
            with!([app] move |channel, cx| channel.map(|ByName(channel)| panel(&app, &channel, cx))),
        ))
}

#[derive(Clone)]
struct ByName(Rc<Item>);
impl PartialEq for ByName {
    fn eq(&self, other: &Self) -> bool {
        key(&self.0) == key(&other.0)
    }
}

fn panel(app: &App, channel: &Rc<Item>, cx: &mut Context) -> View {
    let guide = app.watch(
        cx,
        with!([channel] move || {
            let (source, id) = (channel.source_id, channel.id.clone());
            move |engine: &iptv_core::Engine| engine.guide(source, &id, 12)
        }),
    );
    let play = with!([app, channel] move || super::cards::open(&app, &channel));
    column().w(PANEL_WIDTH).shrink_0().h_full().pb(24.).child(
        column()
            .w_full()
            .flex_grow(1.)
            .flex_basis(0.)
            .p(20.)
            .gap(16.)
            .items_stretch()
            .rounded(18.)
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_start()
                    .child(picture(app, channel.image.as_deref(), ObjectFit::Contain, (120., 60.), 6., || {
                        row().items_center().justify_center().bg(rgb(RAISED)).child(icon(Icon::Tv, 24., 0x5c4c46))
                    }))
                    .child(icon_button(Icon::X, "Fermer").on_click(with!([app] move || { app.channel.set(None); }))),
            )
            .child(serif(channel.name.clone(), 26.))
            .child(
                row()
                    .gap(10.)
                    .items_center()
                    .child(primary(Some(Icon::Play), "Regarder").on_click(play))
                    .child(list_buttons(app, key(channel))),
            )
            .child(scroll(cx.state(0.)).scrollbar_style(thin_bar()).w_full().flex_grow(1.).flex_basis(0.).child(
                loaded(
                    guide,
                    with!([app, channel] move |guide: Rc<Vec<Programme>>, _| {
                        programmes(&app, &channel, &guide)
                    }),
                ),
            )),
    )
}

fn programmes(app: &App, channel: &Rc<Item>, guide: &[Programme]) -> View {
    let now = now_ms() / 1000;
    if guide.is_empty() {
        return muted("Le fournisseur ne donne pas le programme de cette chaîne.", 13.).text_wrap(true).pt(8.);
    }
    let lines = guide.iter().filter(|programme| programme.end > now).map(|programme| {
        let current = programme.start <= now;
        let line = column()
            .w_full()
            .py(12.)
            .gap(5.)
            .items_stretch()
            .border_edges(zgx::scene::Insets { top: 1., ..Default::default() })
            .border_color(rgb(BORDER))
            .child(
                text(format!("{} à {}", hour(programme.start), hour(programme.end)))
                    .text_size(12.)
                    .text_color(rgb(if current { PRIMARY } else { MUTED })),
            )
            .child(text(programme.title.clone()).font_weight(500).text_wrap(true));
        if !current {
            return line;
        }
        let length = (programme.end - programme.start).max(1);
        let line = line
            .when(!programme.description.is_empty(), |line| {
                line.child(muted(programme.description.clone(), 13.).text_wrap(true).line_clamp(5).line_height(19.))
            })
            .child(bar((now - programme.start) as f32 / length as f32, PANEL_WIDTH - 54.).mt(4.));
        // Channels that keep what they aired can start the programme over.
        let again = Target::CatchUp { id: channel.id.clone(), start: programme.start, minutes: (length + 59) / 60 };
        let name = format!("{} : {}", channel.name, programme.title);
        line.when(channel.archive_days > 0, |line| {
            line.child(
                secondary(Some(Icon::Refresh), "Reprendre au début")
                    .mt(6.)
                    .on_click(with!([app, channel] move || app.play(channel.source_id, &name, again.clone()))),
            )
        })
    });
    column().w_full().pr(10.).items_stretch().children(lines.collect::<Vec<_>>())
}
