//! Test 1 bis (plan B) : la même vidéo lue par mpv, dans une fenêtre GPUI.
//!
//! `test-video-gpui [fichier ou adresse] [--quitter=N]`
#![cfg_attr(windows, windows_subsystem = "windows")]
use gpui::{
    App, Bounds, ClickEvent, Context, ObjectFit, Render, RenderImage, SharedString, Window, WindowBounds,
    WindowOptions, canvas, div, img, prelude::*, px, rgb, rgba, size,
};
use spike_commun::{Arguments, Failure, Meter, Playback, Shared, arguments, mpv_engine::SeekMode, report};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

struct Screen {
    playback: Playback,
    shown: Option<Arc<RenderImage>>,
    paused: bool,
    stats: SharedString,
}

impl Screen {
    /// The latest picture as an image of GPUI's. Each is a new image, so the
    /// last one's texture is given back.
    fn take_picture(&mut self, window: &mut Window) {
        let shared = &self.playback.shared;
        let Some(picture) = shared.latest.lock().unwrap().take() else {
            return;
        };
        let start = Instant::now();
        let (width, height) = picture.size;
        let mut pixels = picture.pixels;
        // mpv leaves the fourth byte without meaning; GPUI reads it as alpha.
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        // GPUI's images are B, G, R, A already, whatever the type is called.
        let Some(buffer) = image::RgbaImage::from_raw(width, height, pixels) else {
            return;
        };
        let next = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        if let Some(last) = self.shown.replace(next) {
            let _ = window.drop_image(last);
        }
        shared.upload_micros.store(start.elapsed().as_micros() as u64, Relaxed);
        shared.shown.fetch_add(1, Relaxed);
    }
}

fn control(
    id: &'static str,
    label: &'static str,
    color: u32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(38.))
        .px(px(16.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .bg(rgb(color))
        .cursor_pointer()
        .child(label)
        .on_click(on_click)
}

fn measure(shared: Arc<Shared>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let scale = window.scale_factor();
            let pixels = |length: gpui::Pixels| (f32::from(length) * scale).round() as u32;
            let size = (pixels(bounds.size.width), pixels(bounds.size.height));
            let mut wanted = shared.wanted.lock().unwrap();
            if *wanted != size {
                *wanted = size;
                drop(wanted);
                shared.wake();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

impl Render for Screen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_picture(window);
        window.request_animation_frame();
        let seek = |by: f64| {
            let player = self.playback.player.clone();
            move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                let _ = player.seek(by, SeekMode::Relative);
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0d1117))
            .text_color(rgb(0xe6edf6))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(measure(self.playback.shared.clone()))
                    .children(
                        self.shown
                            .clone()
                            .map(|picture| img(picture).absolute().size_full().object_fit(ObjectFit::Fill)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(24.))
                            .bottom(px(24.))
                            .p(px(12.))
                            .flex()
                            .gap(px(10.))
                            .rounded(px(14.))
                            .bg(rgba(0x101722cc))
                            .child(control("back", "- 10 s", 0x2b3a52, seek(-10.)))
                            .child(control(
                                "pause",
                                if self.paused { "Lecture" } else { "Pause" },
                                0x3f7cff,
                                cx.listener(|this, _, _, cx| {
                                    if this.playback.player.pause(!this.paused).is_ok() {
                                        this.paused = !this.paused;
                                        cx.notify();
                                    }
                                }),
                            ))
                            .child(control("forward", "+ 10 s", 0x2b3a52, seek(10.))),
                    ),
            )
            .child(div().p(px(12.)).child(self.stats.clone()))
    }
}

fn refresh_stats(mut meter: Meter, quit_after: Option<u64>, cx: &mut Context<Screen>) {
    cx.spawn(async move |this, cx| {
        let opened = Instant::now();
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let line = meter.line();
            let alive = this.update(cx, |this, cx| {
                this.stats = line.into();
                cx.notify();
            });
            if alive.is_err() {
                return;
            }
            if quit_after.is_some_and(|limit| opened.elapsed().as_secs() >= limit) {
                cx.update(|cx| cx.quit());
                return;
            }
        }
    })
    .detach();
}

fn main() {
    report(run);
}

fn run() -> Result<(), Failure> {
    let Arguments { source, quit_after } = arguments()?;
    let playback = Playback::start(&source)?;
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("Test 1 bis : mpv dans GPUI".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(|cx| {
                        refresh_stats(playback.meter(), quit_after, cx);
                        Screen { playback, shown: None, paused: false, stats: "Démarrage".into() }
                    })
                },
            )
            .detach();
        });
    Ok(())
}
