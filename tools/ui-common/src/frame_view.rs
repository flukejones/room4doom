//! Shader widget showing a CPU-rendered BGRA frame as a texture.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::mem;
use std::sync::Arc;

use iced::widget::shader::{Pipeline, Primitive, Program, Viewport};
use iced::widget::{Widget as _, shader};
use iced::{Element, Length, Rectangle, mouse};

use crate::next_id;

/// Keys one view's texture; make it once per view, not on every `view` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameId(u64);

/// A CPU-rendered frame; bump `revision` whenever `bgra` changes.
#[derive(Default)]
pub struct Frame {
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    /// `0xAARRGGBB` pixels in little-endian byte order, rows top to bottom.
    pub bgra: Vec<u8>,
}

struct Slot {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    written: Option<u64>,
    live: bool,
}

#[derive(Clone, Debug)]
struct FramePrimitive {
    id: FrameId,
    frame: Arc<Frame>,
}

/// Iced trims after each window's draw, so a multi-window app can re-upload a frame each redraw.
pub struct FramePipeline {
    render: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    texture_format: wgpu::TextureFormat,
    slots: HashMap<FrameId, Slot>,
    #[cfg(test)]
    writes: usize,
}

impl FrameId {
    pub fn unique() -> Self {
        Self(next_id())
    }
}

// Omits `bgra` so logging a primitive cannot dump the pixel buffer.
impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("revision", &self.revision)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Fills its bounds with `frame`, uploading only when its revision or size changes.
pub fn frame_view<'a, M: 'a>(id: FrameId, frame: Arc<Frame>) -> Element<'a, M> {
    shader(FramePrimitive {
        id,
        frame,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .boxed()
}

impl<M> Program<M> for FramePrimitive {
    type State = ();
    type Primitive = Self;

    fn draw(&self, _: &Self::State, _: mouse::Cursor, _: Rectangle) -> Self {
        self.clone()
    }
}

impl Primitive for FramePrimitive {
    type Pipeline = FramePipeline;

    fn prepare(
        &self,
        pipeline: &mut FramePipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &Rectangle,
        _: &Viewport,
    ) {
        let frame = &*self.frame;
        if frame.width == 0 || frame.height == 0 {
            pipeline.slots.remove(&self.id);
            return;
        }
        let size = wgpu::Extent3d {
            width: frame.width,
            height: frame.height,
            depth_or_array_layers: 1,
        };
        let slot = match pipeline.slots.entry(self.id) {
            Entry::Occupied(slot) if slot.get().texture.size() == size => slot.into_mut(),
            slot => {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("frame_view"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: pipeline.texture_format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("frame_view"),
                    layout: &pipeline.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                    ],
                });
                slot.insert_entry(Slot {
                    texture,
                    bind_group,
                    written: None,
                    live: false,
                })
                .into_mut()
            }
        };
        slot.live = true;
        if slot.written != Some(frame.revision) {
            assert_eq!(
                frame.bgra.len(),
                frame.width as usize * frame.height as usize * 4,
                "frame bytes must hold width * height BGRA pixels"
            );
            queue.write_texture(
                slot.texture.as_image_copy(),
                &frame.bgra,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(frame.width * 4),
                    rows_per_image: None,
                },
                size,
            );
            slot.written = Some(frame.revision);
            #[cfg(test)]
            {
                pipeline.writes += 1;
            }
        }
    }

    fn draw(&self, pipeline: &FramePipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        if let Some(slot) = pipeline.slots.get(&self.id) {
            render_pass.set_pipeline(&pipeline.render);
            render_pass.set_bind_group(0, &slot.bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }
        true
    }
}

impl Pipeline for FramePipeline {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame_view"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float {
                            filterable: true,
                        },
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
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame_view"),
            source: wgpu::ShaderSource::Wgsl(include_str!("frame_view.wgsl").into()),
        });
        let render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("frame_view"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("frame_view"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("frame_view"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..wgpu::SamplerDescriptor::default()
        });
        // Sampling decodes what the target re-encodes, so frame bytes pass through unchanged.
        let texture_format = if format.is_srgb() {
            wgpu::TextureFormat::Bgra8UnormSrgb
        } else {
            wgpu::TextureFormat::Bgra8Unorm
        };
        Self {
            render,
            layout,
            sampler,
            texture_format,
            slots: HashMap::new(),
            #[cfg(test)]
            writes: 0,
        }
    }

    fn trim(&mut self) {
        self.slots.retain(|_, slot| mem::take(&mut slot.live));
    }
}

#[cfg(test)]
mod tests {
    use iced::Size;
    use iced::advanced::renderer::Scale;

    use super::*;

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline: FramePipeline,
    }

    impl Gpu {
        fn new(target: wgpu::TextureFormat) -> Self {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            )
            .expect("frame view tests need a wgpu adapter");
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                    .expect("frame view tests need a wgpu device");
            let pipeline = FramePipeline::new(&device, &queue, target);
            Self {
                device,
                queue,
                pipeline,
            }
        }

        fn prepare(&mut self, id: FrameId, frame: Frame) -> FramePrimitive {
            let primitive = FramePrimitive {
                id,
                frame: Arc::new(frame),
            };
            primitive.prepare(
                &mut self.pipeline,
                &self.device,
                &self.queue,
                &Rectangle::with_size(Size::new(8., 8.)),
                &Viewport::with_physical_size(Size::new(8, 8), Scale::default()),
            );
            primitive
        }
    }

    fn blank(revision: u64, side: u32) -> Frame {
        Frame {
            revision,
            width: side,
            height: side,
            bgra: vec![0; side as usize * side as usize * 4],
        }
    }

    #[test]
    fn frame_bytes_reach_the_target_unchanged_for_srgb_and_linear_targets() {
        // 64 pixels make a 256-byte row, the alignment `copy_texture_to_buffer` requires.
        let (width, height) = (64, 2);
        let bgra: Vec<u8> = (0..128u8)
            .flat_map(|i| {
                [
                    i * 2,
                    [0x40, 0x80, 0xC0][usize::from(i % 3)],
                    0xFF - i,
                    0xFF,
                ]
            })
            .collect();
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        for target in [
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Bgra8Unorm,
        ] {
            let mut gpu = Gpu::new(target);
            let primitive = gpu.prepare(
                FrameId::unique(),
                Frame {
                    revision: 1,
                    width,
                    height,
                    bgra: bgra.clone(),
                },
            );
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("frame_view_target"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: target,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame_view_readback"),
                size: u64::from(width * 4 * height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("frame_view_target"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                Primitive::draw(&primitive, &gpu.pipeline, &mut pass);
            }
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                },
                size,
            );
            gpu.queue.submit([encoder.finish()]);
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |mapped| {
                mapped.expect("readback buffer maps");
            });
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("readback completes");
            let mapped = slice.get_mapped_range().expect("readback range");
            assert_eq!(&*mapped, bgra.as_slice(), "{target:?} target bytes");
        }
    }

    #[test]
    fn texture_is_written_only_when_revision_or_size_changes() {
        let mut gpu = Gpu::new(wgpu::TextureFormat::Bgra8UnormSrgb);
        let id = FrameId::unique();
        gpu.prepare(id, blank(1, 4));
        gpu.prepare(id, blank(1, 4));
        assert_eq!(
            gpu.pipeline.writes, 1,
            "an unchanged frame is not uploaded again"
        );
        gpu.prepare(id, blank(2, 4));
        assert_eq!(gpu.pipeline.writes, 2, "a new revision is uploaded");
        gpu.prepare(id, blank(2, 8));
        assert_eq!(gpu.pipeline.writes, 3, "a resized frame is uploaded");
        let size = gpu.pipeline.slots[&id].texture.size();
        assert_eq!(
            (size.width, size.height),
            (8, 8),
            "a resized frame gets a texture of its new size"
        );
    }

    #[test]
    fn trim_drops_textures_not_prepared_since_the_previous_trim() {
        let mut gpu = Gpu::new(wgpu::TextureFormat::Bgra8UnormSrgb);
        let (a, b) = (FrameId::unique(), FrameId::unique());
        gpu.prepare(a, blank(1, 4));
        gpu.prepare(b, blank(1, 4));
        gpu.pipeline.trim();
        gpu.prepare(a, blank(1, 4));
        gpu.pipeline.trim();
        assert!(
            gpu.pipeline.slots.contains_key(&a),
            "a view drawn since the last trim keeps its texture"
        );
        assert!(
            !gpu.pipeline.slots.contains_key(&b),
            "a view not drawn since the last trim loses its texture"
        );
        assert_eq!(
            gpu.pipeline.writes, 2,
            "a kept texture is not uploaded again"
        );
    }
}
