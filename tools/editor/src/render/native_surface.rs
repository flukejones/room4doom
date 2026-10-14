//! Share an IOSurface-backed NV12 render target with GPUI's Metal compositor.

use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFType};
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBuffer,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetWidthOfPlane, CVPixelBufferPool,
    kCVMetalTextureUsage, kCVPixelBufferHeightKey, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};
use objc2_metal::{MTLPixelFormat, MTLTextureType, MTLTextureUsage};
use wgpu_hal::{api::Metal, metal::Device as MetalDevice};

const NV12_WGSL: &str = include_str!("shaders/nv12.wgsl");
/// Per NV12 plane index: the CoreVideo Metal view format and the matching wgpu format.
const NV12_PLANES: [(MTLPixelFormat, wgpu::TextureFormat); 2] = [
    (MTLPixelFormat::R8Unorm, wgpu::TextureFormat::R8Unorm),
    (MTLPixelFormat::RG8Unorm, wgpu::TextureFormat::Rg8Unorm),
];

pub(super) struct SurfaceCache {
    textures: CFRetained<CVMetalTextureCache>,
    pool: Option<(u32, u32, CFRetained<CVPixelBufferPool>)>,
    colour_format: wgpu::TextureFormat,
    colour: Option<(wgpu::Texture, wgpu::BindGroup)>,
    colour_layout: wgpu::BindGroupLayout,
    luma: wgpu::RenderPipeline,
    chroma: wgpu::RenderPipeline,
}

pub(super) struct NativeTarget {
    /// The canvas renders here; `SurfaceCache::convert` writes it into `pixels` as NV12.
    pub colour: wgpu::Texture,
    pub pixels: CFRetained<CVPixelBuffer>,
    colour_bind: wgpu::BindGroup,
    luma: Plane,
    chroma: Plane,
}

struct Plane {
    view: wgpu::TextureView,
    // CoreVideo requires this wrapper to live until the producer finishes.
    _native: CFRetained<CVMetalTexture>,
}

impl SurfaceCache {
    pub fn new(device: &wgpu::Device, colour_format: wgpu::TextureFormat) -> Result<Self, String> {
        // SAFETY: the canvas device was created with the Metal backend.
        let metal = unsafe { device.as_hal::<Metal>() }.ok_or("canvas device is not Metal")?;
        let usage = CFNumber::new_i64(
            i64::try_from((MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead).0)
                .expect("Metal texture usage fits i64"),
        );
        // SAFETY: the framework exports a process-lifetime dictionary key.
        let texture_attributes =
            CFDictionary::from_slices(&[unsafe { kCVMetalTextureUsage }], &[&*usage]);
        let mut cache = ptr::null_mut();
        // SAFETY: the device and out pointer are live for this call.
        let status = unsafe {
            CVMetalTextureCache::create(
                None,
                None,
                metal.raw_device(),
                Some(texture_attributes.as_opaque()),
                NonNull::from(&mut cache),
            )
        };
        if status != kCVReturnSuccess {
            return Err(format!("CoreVideo texture cache: {status}"));
        }
        let cache = NonNull::new(cache).ok_or("CoreVideo returned no texture cache")?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("editor-nv12"),
            source: wgpu::ShaderSource::Wgsl(NV12_WGSL.into()),
        });
        let colour_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("editor-nv12-colour"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float {
                        filterable: false,
                    },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("editor-nv12"),
            bind_group_layouts: &[Some(&colour_layout)],
            immediate_size: 0,
        });
        Ok(Self {
            // SAFETY: successful creation transfers one retained reference.
            textures: unsafe { CFRetained::from_raw(cache) },
            pool: None,
            colour_format,
            colour: None,
            colour_layout,
            luma: plane_pipeline(device, &shader, &layout, "fs_luma", NV12_PLANES[0].1),
            chroma: plane_pipeline(device, &shader, &layout, "fs_chroma", NV12_PLANES[1].1),
        })
    }

    pub fn target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Result<NativeTarget, String> {
        // Release cache entries from completed frames. Live NativeTargets keep
        // their own wrappers until the producer has finished with them.
        self.textures.flush(0);
        if self
            .pool
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != (width, height))
        {
            self.pool = Some((width, height, create_pool(width, height)?));
        }
        let mut pixels = ptr::null_mut();
        // CoreVideo only recycles buffers once both the scene and the GPU's
        // retained CVMetalTexture wrappers have released them.
        // SAFETY: the pool and out pointer remain live throughout this call.
        let status = unsafe {
            CVPixelBufferPool::create_pixel_buffer(
                None,
                &self.pool.as_ref().expect("initialized above").2,
                NonNull::from(&mut pixels),
            )
        };
        if status != kCVReturnSuccess {
            return Err(format!("canvas IOSurface: {status}"));
        }
        let pixels = NonNull::new(pixels).ok_or("CoreVideo returned no image buffer")?;
        // SAFETY: successful creation transfers one retained reference.
        let pixels = unsafe { CFRetained::from_raw(pixels) };
        let luma = self.plane(device, &pixels, 0)?;
        let chroma = self.plane(device, &pixels, 1)?;
        let (colour, colour_bind) = self.colour(device, width, height);
        Ok(NativeTarget {
            colour,
            pixels,
            colour_bind,
            luma,
            chroma,
        })
    }

    /// Encode the conversion of `target.colour` into its NV12 planes and submit it.
    pub fn convert(&self, device: &wgpu::Device, queue: &wgpu::Queue, target: &NativeTarget) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("editor-nv12-encoder"),
        });
        for (pipeline, plane) in [(&self.luma, &target.luma), (&self.chroma, &target.chroma)] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("editor-nv12-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &plane.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &target.colour_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }

    fn colour(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::BindGroup) {
        let (texture, bind) = match self.colour.take() {
            Some(cached) if (cached.0.width(), cached.0.height()) == (width, height) => cached,
            _ => {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("editor-canvas-colour"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.colour_format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("editor-nv12-colour"),
                    layout: &self.colour_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    }],
                });
                (texture, bind)
            }
        };
        self.colour = Some((texture.clone(), bind.clone()));
        (texture, bind)
    }

    fn plane(
        &self,
        device: &wgpu::Device,
        pixels: &CVPixelBuffer,
        plane: usize,
    ) -> Result<Plane, String> {
        let (metal_format, format) = NV12_PLANES[plane];
        let width = CVPixelBufferGetWidthOfPlane(pixels, plane);
        let height = CVPixelBufferGetHeightOfPlane(pixels, plane);
        let mut native = ptr::null_mut();
        // SAFETY: this cache belongs to the canvas device; plane, format and size come from this NV12 buffer.
        let status = unsafe {
            CVMetalTextureCache::create_texture_from_image(
                None,
                &self.textures,
                pixels,
                None,
                metal_format,
                width,
                height,
                plane,
                NonNull::from(&mut native),
            )
        };
        if status != kCVReturnSuccess {
            return Err(format!("canvas Metal plane {plane}: {status}"));
        }
        let native = NonNull::new(native).ok_or("CoreVideo returned no Metal wrapper")?;
        // SAFETY: successful creation transfers one retained reference.
        let native: CFRetained<CVMetalTexture> = unsafe { CFRetained::from_raw(native) };
        let metal =
            CVMetalTextureGetTexture(&native).ok_or("CoreVideo returned no Metal texture")?;
        let width = u32::try_from(width).map_err(|_| "canvas plane width exceeds u32")?;
        let height = u32::try_from(height).map_err(|_| "canvas plane height exceeds u32")?;
        // SAFETY: CoreVideo created a single-mip, single-layer texture of this format and size on this device.
        let imported = unsafe {
            MetalDevice::texture_from_raw(
                metal,
                format,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu_hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            )
        };
        let descriptor = wgpu::TextureDescriptor {
            label: Some("editor-gpui-surface-plane"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        };
        // SAFETY: the imported texture belongs to this Metal device and matches
        // the descriptor. Its native reference is owned by the wgpu wrapper.
        let texture = unsafe {
            device.create_texture_from_hal::<Metal>(
                imported,
                &descriptor,
                wgpu::TextureUses::UNINITIALIZED,
            )
        };
        Ok(Plane {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            _native: native,
        })
    }
}

fn plane_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    entry_point: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry_point),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry_point),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_pool(width: u32, height: u32) -> Result<CFRetained<CVPixelBufferPool>, String> {
    let properties = CFDictionary::<CFType, CFType>::empty();
    let w = CFNumber::new_i64(i64::from(width));
    let h = CFNumber::new_i64(i64::from(height));
    let format = CFNumber::new_i64(i64::from(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange));
    // SAFETY: these are process-lifetime framework dictionary keys.
    let keys = unsafe {
        [
            kCVPixelBufferIOSurfacePropertiesKey,
            kCVPixelBufferWidthKey,
            kCVPixelBufferHeightKey,
            kCVPixelBufferPixelFormatTypeKey,
        ]
    };
    let values: [&CFType; 4] = [
        properties.as_opaque().as_ref(),
        (*w).as_ref(),
        (*h).as_ref(),
        (*format).as_ref(),
    ];
    let attributes = CFDictionary::from_slices(&keys, &values);
    let mut pool = ptr::null_mut();
    // SAFETY: the attributes describe IOSurface-backed NV12 buffers; the out pointer is valid for this call.
    let status = unsafe {
        CVPixelBufferPool::create(
            None,
            None,
            Some(attributes.as_opaque()),
            NonNull::from(&mut pool),
        )
    };
    if status != kCVReturnSuccess {
        return Err(format!("canvas pixel buffer pool: {status}"));
    }
    let pool = NonNull::new(pool).ok_or("CoreVideo returned no pixel buffer pool")?;
    // SAFETY: successful creation transfers one retained reference.
    Ok(unsafe { CFRetained::from_raw(pool) })
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;
    use objc2_core_video::{
        CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
        CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    };

    const BGRA_RED: [u8; 4] = [0, 0, 255, 255];
    const BGRA_GREEN: [u8; 4] = [0, 255, 0, 255];
    const BGRA_BLUE: [u8; 4] = [255, 0, 0, 255];
    const BGRA_WHITE: [u8; 4] = [255, 255, 255, 255];
    const BGRA_BLACK: [u8; 4] = [0, 0, 0, 255];

    #[test]
    fn nv12_planes_hold_full_range_bt601_with_averaged_chroma() {
        let (device, queue) = metal_device();
        let mut cache = SurfaceCache::new(&device, wgpu::TextureFormat::Bgra8Unorm)
            .expect("native texture cache");
        let mut target = cache.target(&device, 4, 2).expect("native render target");
        let row = [BGRA_RED, BGRA_BLUE, BGRA_WHITE, BGRA_BLACK];
        convert_bgra(&device, &queue, &cache, &mut target, &[row, row].concat());
        let (luma, chroma) = read_planes(&target.pixels);
        // Hand-worked full-range BT.601: red Y 76, blue Y 29; red|blue averages to Cb 170, Cr 181.
        for luma_row in &luma {
            assert_near(luma_row, &[76, 29, 255, 0]);
        }
        assert_eq!(chroma.len(), 1);
        assert_near(&chroma[0], &[170, 181, 128, 128]);
    }

    #[test]
    fn native_targets_preserve_shared_pixels_across_frames_and_resize() {
        let (device, queue) = metal_device();
        let mut cache = SurfaceCache::new(&device, wgpu::TextureFormat::Bgra8Unorm)
            .expect("native texture cache");
        // An odd width also exercises CoreVideo's rounded-up chroma plane.
        let mut target = cache.target(&device, 3, 2).expect("native render target");
        convert_bgra(&device, &queue, &cache, &mut target, &[BGRA_RED; 6]);
        // The scene can retain an image after the producer has released its
        // target. Later paints and resizing must not overwrite that image.
        let pixels = target.pixels;
        for (width, height, colour) in [(3, 2, BGRA_GREEN), (3, 2, BGRA_BLUE), (5, 1, BGRA_WHITE)] {
            let mut next = cache.target(&device, width, height).expect("next target");
            let count = usize::try_from(width * height).expect("pixel count fits usize");
            convert_bgra(&device, &queue, &cache, &mut next, &vec![colour; count]);
            assert_gpui_shows(&next.pixels, colour);
            assert_gpui_shows(&pixels, BGRA_RED);
        }
    }

    fn metal_device() -> (wgpu::Device, wgpu::Queue) {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }))
        .expect("Metal adapter");
        pollster::block_on(adapter.request_device(&Default::default()))
            .expect("native target test device")
    }

    fn convert_bgra(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &SurfaceCache,
        target: &mut NativeTarget,
        bgra: &[[u8; 4]],
    ) {
        // The canvas colour texture is not copyable; bind an uploaded stand-in in its place.
        let size = target.colour.size();
        let source = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-bgra-source"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target.colour.format(),
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bgra.as_flattened(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: None,
            },
            size,
        );
        let view = source.create_view(&wgpu::TextureViewDescriptor::default());
        target.colour_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("test-bgra-source"),
            layout: &cache.colour_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        cache.convert(device, queue, target);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("native target conversion completes");
    }

    /// Rows of the luma plane, and rows of the chroma plane as interleaved Cb, Cr bytes.
    fn read_planes(pixels: &CVPixelBuffer) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let flags = CVPixelBufferLockFlags::ReadOnly;
        assert_eq!(
            // SAFETY: the retained buffer is no longer in use by the producer.
            unsafe { CVPixelBufferLockBaseAddress(pixels, flags) },
            kCVReturnSuccess
        );
        let [luma, chroma] = [(0, 1), (1, 2)].map(|(plane, channels)| {
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, plane);
            let width = CVPixelBufferGetWidthOfPlane(pixels, plane) * channels;
            let height = CVPixelBufferGetHeightOfPlane(pixels, plane);
            let data = CVPixelBufferGetBaseAddressOfPlane(pixels, plane).cast::<u8>();
            assert!(!data.is_null());
            // SAFETY: successful read-only locking exposes `height` complete rows of this plane.
            let bytes = unsafe { slice::from_raw_parts(data, stride * height) };
            bytes
                .chunks_exact(stride)
                .map(|row| row[..width].to_vec())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            // SAFETY: use the same read-only flags as the successful lock above.
            unsafe { CVPixelBufferUnlockBaseAddress(pixels, flags) },
            kCVReturnSuccess
        );
        (luma, chroma)
    }

    fn assert_near(actual: &[u8], expected: &[u8]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!(a.abs_diff(*e) <= 1, "{actual:?} vs {expected:?}");
        }
    }

    /// Decodes every pixel with GPUI's `surface_fragment` YCbCr matrix and compares it to `bgra`.
    fn assert_gpui_shows(pixels: &CVPixelBuffer, [blue, green, red, _]: [u8; 4]) {
        let (luma, chroma) = read_planes(pixels);
        for (y, luma_row) in luma.iter().enumerate() {
            for (x, luma) in luma_row.iter().enumerate() {
                let cb_cr = &chroma[y / 2][x / 2 * 2..][..2];
                let [y, cb, cr] = [*luma, cb_cr[0], cb_cr[1]].map(|v| f32::from(v) / 255.0);
                let shown = [
                    y + 1.402 * cr - 0.701,
                    y - 0.3441 * cb - 0.7141 * cr + 0.5291,
                    y + 1.772 * cb - 0.886,
                ];
                for (shown, source) in shown.iter().zip([red, green, blue]) {
                    let shown = shown.clamp(0.0, 1.0) * 255.0;
                    assert!(
                        (shown - f32::from(source)).abs() <= 2.0,
                        "{shown} vs {source}"
                    );
                }
            }
        }
    }
}
