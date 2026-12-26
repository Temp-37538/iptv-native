//! mpv's picture as a box of the interface.
use crate::{app::App, with};
use iptv_player::Picture;
use zgx::{compose::prelude::*, reactive::Signal};
use zgx_desktop::{
    viewport::{Viewport, ViewportFrame},
    wgpu,
};

/// What plays, filling its box.
pub fn view(app: &App) -> View {
    let view = zgx_desktop::viewport::view(Video { app: app.clone(), gpu: None });
    // Drawn again only when asked: a paused picture costs nothing, and mpv's
    // own clock paces the others.
    gpu_view("Video", &view).on_mount(with!([app] move |mounted| {
        // Out of sight, as in a minimized window, nothing is drawn: it is once
        // back.
        let seen = [mounted.observe_shown(), mounted.observe_visibility()];
        mounted.retain(app.runtime.effect(with!([app, view] move || {
            app.playback.redraw.get();
            if seen.iter().flatten().all(Signal::get) {
                view.invalidate();
            }
        })));
    }))
}

struct Gpu {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    picture: Option<((u32, u32), wgpu::Texture, wgpu::BindGroup)>,
}

struct Video {
    app: App,
    gpu: Option<Gpu>,
}

impl Viewport for Video {
    fn render(&mut self, frame: &mut ViewportFrame<'_>) {
        let remote = self.app.playback.remote();
        remote.resize(frame.size);
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(frame.device, frame.format));
        if let Some(picture) = remote.take_picture() {
            gpu.upload(frame.device, frame.queue, &picture);
            remote.recycle(picture);
        }
        let mut pass = frame.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame.target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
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
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None },
            extent,
        );
    }
}
