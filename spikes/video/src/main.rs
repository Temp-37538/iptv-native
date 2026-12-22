//! Test 1 : une vidéo lue par mpv, dessinée dans une fenêtre zgx, avec des
//! boutons par-dessus.
//!
//! `test-video [fichier ou adresse]` ; sans argument, `test.mp4` à côté du
//! programme. `--quitter=N` ferme la fenêtre après N secondes.
#![cfg_attr(windows, windows_subsystem = "windows")]
use spike_commun::{
    Arguments, Failure, Picture, Playback, Shared, arguments, mpv_engine, open, report,
};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use zgx::compose::prelude::*;
use zgx_desktop::{
    Application, WindowOptions,
    viewport::{Viewport, ViewportFrame},
    wgpu,
};

struct Gpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    picture: Option<((u32, u32), wgpu::Texture, wgpu::BindGroup)>,
}

/// Shows the latest picture in its box.
struct Video {
    shared: Arc<Shared>,
    gpu: Option<Gpu>,
}

impl Viewport for Video {
    fn render(&mut self, frame: &mut ViewportFrame<'_>) {
        {
            let mut wanted = self.shared.wanted.lock().unwrap();
            if *wanted != frame.size {
                *wanted = frame.size;
                drop(wanted);
                self.shared.wake();
            }
        }
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(frame.device, frame.format));
        let latest = self.shared.latest.lock().unwrap().take();
        if let Some(picture) = latest {
            let start = Instant::now();
            gpu.upload(frame.device, frame.queue, &picture);
            self.shared.upload_micros.store(start.elapsed().as_micros() as u64, Relaxed);
            self.shared.shown.fetch_add(1, Relaxed);
            *self.shared.spare.lock().unwrap() = picture.pixels;
        }
        let mut pass = frame.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame.target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some((_, _, bind)) = &gpu.picture {
            pass.set_pipeline(&gpu.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    fn device_changed(&mut self) {
        self.gpu = None;
    }
}

const SHADER: &str = r#"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vertex(@builtin(vertex_index) index: u32) -> Out {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return Out(vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment fn fragment(in: Out) -> @location(0) vec4<f32> {
    return vec4(textureSample(picture, smooth_sampler, in.uv).rgb, 1.0);
}
"#;

impl Gpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("video"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout, picture: None }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &Picture) {
        let (width, height) = picture.size;
        let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        if self.picture.as_ref().is_none_or(|(size, ..)| *size != picture.size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("video"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            });
            self.picture = Some((picture.size, texture, bind));
        }
        let (_, texture, _) = self.picture.as_ref().unwrap();
        queue.write_texture(
            texture.as_image_copy(),
            &picture.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            extent,
        );
    }
}

fn control(label: &str) -> View {
    button()
        .h(38.)
        .px(16.)
        .rounded(8.)
        .items_center()
        .bg(rgb(0x2b3a52))
        .hover(|style| style.bg(rgb(0x3b4f70)))
        .child(text(label))
}

fn main() {
    report(run);
}

fn run() -> Result<(), Failure> {
    let Arguments { source, quit_after } = arguments()?;
    let playback = Playback::start(&source)?;
    let (player, shared) = (playback.player.clone(), playback.shared.clone());
    let mut meter = playback.meter();

    Application::new()
        .window(WindowOptions {
            title: "Test 1 : mpv dans zgx".into(),
            width: 1100.,
            height: 720.,
            ..Default::default()
        })
        .run({
            move |cx| {
                let view = zgx_desktop::viewport::view(Video { shared: shared.clone(), gpu: None });
                view.animate(true);
                let paused = cx.ui.signal(false);
                let address = cx.ui.signal(String::new());
                let stats = cx.ui.signal("Démarrage".to_owned());

                let play = {
                    let (player, address, shared) = (player.clone(), address.clone(), shared.clone());
                    move || {
                        let wanted = address.get();
                        if wanted.trim().is_empty() {
                            return;
                        }
                        if let Err(error) = open(&player, &wanted) {
                            *shared.message.lock().unwrap() = error.to_string();
                        }
                    }
                };
                let seek = |by: f64| {
                    let player = player.clone();
                    move || {
                        let _ = player.seek(by, mpv_engine::SeekMode::Relative);
                    }
                };
                let toggle = {
                    let (player, paused) = (player.clone(), paused.clone());
                    move || {
                        let next = !paused.get();
                        if player.pause(next).is_ok() {
                            paused.set(next);
                        }
                    }
                };

                let controls = row()
                    .absolute()
                    .left(24.)
                    .bottom(24.)
                    .p(12.)
                    .gap(10.)
                    .items_center()
                    .rounded(14.)
                    .bg(rgba(0x101722cc))
                    .child(control("- 10 s").on_click(seek(-10.)))
                    .child(
                        button()
                            .h(38.)
                            .px(20.)
                            .rounded(8.)
                            .items_center()
                            .bg(rgb(0x3f7cff))
                            .child(text_signal({
                                let paused = paused.clone();
                                move || if paused.get() { "Lecture" } else { "Pause" }.to_string()
                            }))
                            .on_click(toggle),
                    )
                    .child(control("+ 10 s").on_click(seek(10.)));

                cx.render(
                    column()
                        .w_full()
                        .h_full()
                        .bg(rgb(0x0d1117))
                        .text_color(rgb(0xe6edf6))
                        .child(
                            row()
                                .p(12.)
                                .gap(10.)
                                .items_center()
                                .child(
                                    text_input("Adresse", address.clone())
                                        .placeholder("Colle ici une adresse de ton fournisseur ou un chemin de fichier")
                                        .flex_grow(1.)
                                        .h(38.)
                                        .p(9.)
                                        .rounded(8.)
                                        .bg(rgb(0x1a2230)),
                                )
                                .child(control("Lire").on_click(play)),
                        )
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .flex_grow(1.)
                                .child(gpu_view("Vidéo", &view).w_full().h_full())
                                .child(controls),
                        )
                        .child(row().p(12.).child(text_signal({
                            let stats = stats.clone();
                            move || stats.get()
                        }))),
                );

                let window = cx.window.clone();
                cx.tasks.spawn(async move {
                    let opened = Instant::now();
                    loop {
                        zgx::timer::sleep(Duration::from_secs(1)).await;
                        stats.set(meter.line());
                        if quit_after.is_some_and(|limit| opened.elapsed().as_secs() >= limit) {
                            window.close();
                            return;
                        }
                    }
                });
            }
        })
        .map_err(Into::into)
}
