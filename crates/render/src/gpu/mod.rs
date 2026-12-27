// SPDX-License-Identifier: GPL-3.0-or-later
//! Picture work on the graphics card, through wgpu (Vulkan, Metal, Direct3D 12 or OpenGL).
//! Every step is a compute pass that reads some pictures and writes a new one. Passes are
//! collected and sent when a finished picture is read back.

use crate::effects::{self, SpaceTable};
use crate::grade::{Node, Program};
use crate::image::*;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use wgpu::util::DeviceExt;
use yc_core::{BlendMode, Effect, EffectKind, Generator, GeneratorKind, TransitionKind, WindowShape};
use yc_media::Frame;

const KERNELS: &str = include_str!("kernels.wgsl");

/// A picture on the graphics card. It goes back into the pool when nobody holds it any more.
#[derive(Clone)]
pub struct Tex(Arc<Inner>);

struct Inner {
    view: wgpu::TextureView,
    w: usize,
    h: usize,
}

impl Tex {
    pub fn size(&self) -> (usize, usize) {
        (self.0.w, self.0.h)
    }
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipes: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    kernels: Mutex<HashMap<&'static str, wgpu::ComputePipeline>>,
    pool: Mutex<Vec<Tex>>,
    waiting: Mutex<Option<wgpu::CommandEncoder>>,
    buffers: Mutex<Vec<(u64, wgpu::Buffer, wgpu::Buffer)>>,
    empty: Tex,
    nothing: wgpu::Buffer,
    broken: Arc<AtomicBool>,
    format: wgpu::TextureFormat,
    most: usize,
    room: u64,
    name: String,
}

/// A picture on its way back from the graphics card.
pub struct Reading {
    size: u64,
    from: wgpu::Buffer,
    to: wgpu::Buffer,
    done: mpsc::Receiver<bool>,
}

/// The form a picture is read back in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Eight,
    Sixteen,
    /// 16 bits, straight colour with alpha.
    SixteenAlpha,
    Float,
}

/// Waits for something that is done by the time it is asked, or nearly.
fn wait<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// The kernels with an entry point for every `e_` function.
fn source(precise: bool) -> String {
    let mut s = if precise { KERNELS.replace("rgba16float", "rgba32float") } else { KERNELS.to_string() };
    for line in KERNELS.lines() {
        let Some(name) = line.strip_prefix("fn e_").and_then(|l| l.split('(').next()) else { continue };
        s += &format!(
            "\n@compute @workgroup_size(8, 8) fn k_{name}(@builtin(global_invocation_id) g: vec3<u32>) {{
  let s = textureDimensions(OUT);
  if (g.x >= s.x || g.y >= s.y) {{ return; }}
  S = vec2<f32>(s);
  textureStore(OUT, vec2<i32>(g.xy), e_{name}(vec2<f32>(g.xy) + 0.5));
}}\n"
        );
    }
    s
}

impl Gpu {
    /// The best graphics card there is. Processors that only play one are passed over unless
    /// `any` is set. `precise` works with 32 bits per channel instead of 16.
    pub fn new(any: bool, precise: bool) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::empty(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let rank = |a: &wgpu::Adapter| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 2,
            wgpu::DeviceType::Cpu => 9,
        };
        let mut adapters = wait(instance.enumerate_adapters(wgpu::Backends::all()));
        adapters.retain(|a| {
            (any || rank(a) < 9)
                && a.get_downlevel_capabilities().flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
                && a.limits().max_storage_buffers_per_shader_stage >= 3
        });
        // OpenGL only when nothing better is there.
        adapters.sort_by_key(|a| (rank(a), a.get_info().backend == wgpu::Backend::Gl));
        let adapter = adapters.into_iter().next().ok_or("No graphics card that can be used")?;
        let info = adapter.get_info();
        let have = adapter.limits();
        let limits = wgpu::Limits {
            max_texture_dimension_2d: have.max_texture_dimension_2d,
            max_buffer_size: have.max_buffer_size,
            max_storage_buffer_binding_size: have.max_storage_buffer_binding_size,
            ..wgpu::Limits::downlevel_defaults().using_resolution(have.clone())
        };
        let (device, queue) = wait(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let broken = Arc::new(AtomicBool::new(false));
        let flag = broken.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            if !flag.swap(true, Ordering::Relaxed) {
                eprintln!("The graphics card failed, going on without it: {e}");
            }
        }));
        let flag = broken.clone();
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));

        let format = if precise { wgpu::TextureFormat::Rgba32Float } else { wgpu::TextureFormat::Rgba16Float };
        let buffer = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                buffer(0, true),
                picture(1),
                picture(2),
                picture(3),
                picture(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                buffer(6, true),
                buffer(7, false),
            ],
        });
        let pipes = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("kernels"),
            source: wgpu::ShaderSource::Wgsl(source(precise).into()),
        });
        let notes = wait(module.get_compilation_info()).messages;
        if let Some(m) = notes.iter().find(|m| m.message_type == wgpu::CompilationMessageType::Error) {
            return Err(format!("Kernels: {} {:?}", m.message, m.location));
        }
        let nothing = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let empty = Self::texture(&device, format, 1, 1);
        if broken.load(Ordering::Relaxed) {
            return Err("The graphics card does not take the kernels".into());
        }
        Ok(Self {
            layout,
            pipes,
            module,
            kernels: Mutex::default(),
            pool: Mutex::default(),
            waiting: Mutex::default(),
            buffers: Mutex::default(),
            empty,
            nothing,
            broken,
            format,
            most: have.max_texture_dimension_2d as usize,
            room: have.max_storage_buffer_binding_size.min(have.max_buffer_size),
            name: format!("{} ({:?})", info.name, info.backend),
            device,
            queue,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// False after a failure; pictures then have to be made without the card.
    pub fn works(&self) -> bool {
        !self.broken.load(Ordering::Relaxed)
    }

    /// Whether pictures of this size fit.
    pub fn fits(&self, w: usize, h: usize) -> bool {
        w > 0 && h > 0 && w.max(h) <= self.most && (w * h * 16) as u64 <= self.room
    }

    fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, w: usize, h: usize) -> Tex {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Tex(Arc::new(Inner { view, w, h }))
    }

    /// A picture whose old content nobody needs any more. Commands run in the order they were
    /// recorded, so one that is still read by an earlier pass can be written by a later one.
    fn blank(&self, w: usize, h: usize) -> Tex {
        let mut pool = self.pool.lock();
        if let Some(t) = pool.iter().find(|t| t.size() == (w, h) && Arc::strong_count(&t.0) == 1) {
            return t.clone();
        }
        if pool.len() > 48 {
            // Sizes that are no longer in use.
            pool.retain(|t| Arc::strong_count(&t.0) > 1 || t.size() == (w, h));
        }
        let t = Self::texture(&self.device, self.format, w, h);
        pool.push(t.clone());
        t
    }

    fn table(&self, data: &[u8]) -> wgpu::Buffer {
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: data,
            usage: wgpu::BufferUsages::STORAGE,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        waiting: &mut Option<wgpu::CommandEncoder>,
        name: &'static str,
        inputs: &[&Tex],
        params: &[f32],
        table: Option<&wgpu::Buffer>,
        out: &Tex,
        bytes: Option<&wgpu::Buffer>,
        groups: (u32, u32),
    ) {
        let mut kernels = self.kernels.lock();
        let pipe = kernels.entry(name).or_insert_with(|| {
            // Kernels written out in full keep their name.
            let full = matches!(name, "blur_x" | "blur_y" | "out8" | "out16" | "out32");
            let entry = if full { name.to_string() } else { format!("k_{name}") };
            self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&self.pipes),
                module: &self.module,
                entry_point: Some(&entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let none = [0.0f32; 4];
        let params = self.table(bytemuck::cast_slice(if params.is_empty() { &none } else { params }));
        let view = |i: usize| wgpu::BindingResource::TextureView(&inputs.get(i).copied().unwrap_or(&self.empty).0.view);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        // The place for bytes may not be the same buffer as the table.
        let spare = bytes.is_none().then(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                entry(0, params.as_entire_binding()),
                entry(1, view(0)),
                entry(2, view(1)),
                entry(3, view(2)),
                entry(4, view(3)),
                entry(5, wgpu::BindingResource::TextureView(&out.0.view)),
                entry(6, table.unwrap_or(&self.nothing).as_entire_binding()),
                entry(7, bytes.or(spare.as_ref()).unwrap().as_entire_binding()),
            ],
        });
        let encoder = waiting.get_or_insert_with(|| self.device.create_command_encoder(&Default::default()));
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups.0, groups.1, 1);
    }

    /// Runs a kernel over a whole picture.
    fn pass_with(&self, name: &'static str, inputs: &[&Tex], params: &[f32], table: Option<&wgpu::Buffer>, size: (usize, usize)) -> Tex {
        let out = self.blank(size.0, size.1);
        let groups = ((size.0 as u32).div_ceil(8), (size.1 as u32).div_ceil(8));
        self.encode(&mut self.waiting.lock(), name, inputs, params, table, &out, None, groups);
        out
    }

    fn pass(&self, name: &'static str, inputs: &[&Tex], params: &[f32]) -> Tex {
        self.pass_with(name, inputs, params, None, inputs[0].size())
    }

    pub fn solid(&self, w: usize, h: usize, c: Px) -> Tex {
        self.pass_with("solid", &[], &c, None, (w, h))
    }

    pub fn frame(&self, f: &Frame) -> Tex {
        let t = self.table(&f.data);
        self.pass_with(if f.deep { "in16" } else { "in8" }, &[], &[], Some(&t), (f.w, f.h))
    }

    pub fn upload(&self, i: &Image) -> Tex {
        let t = self.table(bytemuck::cast_slice(&i.px));
        self.pass_with("in32", &[], &[], Some(&t), (i.w, i.h))
    }

    /// Starts reading a picture back; the card can go on with the next one meanwhile.
    pub fn read(&self, t: &Tex, depth: Depth) -> Reading {
        let (name, per, flag) = match depth {
            Depth::Eight => ("out8", 4, 0.0),
            Depth::Sixteen => ("out16", 8, 0.0),
            Depth::SixteenAlpha => ("out16", 8, 1.0),
            Depth::Float => ("out32", 16, 0.0),
        };
        let (w, h) = t.size();
        let size = (w * h * per) as u64;
        let mut free = self.buffers.lock();
        let (from, to) = match free.iter().position(|b| b.0 == size) {
            Some(i) => {
                let b = free.swap_remove(i);
                (b.1, b.2)
            }
            None => {
                let make = |usage| {
                    self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
                };
                (
                    make(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC),
                    make(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                )
            }
        };
        drop(free);
        let groups = ((w as u32).div_ceil(8), (h as u32).div_ceil(8));
        // Nothing is written there, but the layout wants a picture that is not read meanwhile.
        let aside = self.blank(1, 1);
        // In one go: another thread may be recording as well.
        let mut waiting = self.waiting.lock();
        self.encode(&mut waiting, name, &[t], &[flag], None, &aside, Some(&from), groups);
        if let Some(mut e) = waiting.take() {
            e.copy_buffer_to_buffer(&from, 0, &to, 0, size);
            self.queue.submit([e.finish()]);
        }
        drop(waiting);
        let (tx, done) = mpsc::channel();
        to.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r.is_ok());
        });
        Reading { size, from, to, done }
    }

    /// The bytes; `None` when the card failed.
    pub fn finish(&self, r: Reading) -> Option<Vec<u8>> {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if !r.done.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or(false) || !self.works() {
            self.broken.store(true, Ordering::Relaxed);
            return None;
        }
        let data = r.to.get_mapped_range(..).ok()?.to_vec();
        r.to.unmap();
        let mut free = self.buffers.lock();
        if free.len() < 8 {
            free.push((r.size, r.from, r.to));
        } else {
            free.clear();
        }
        Some(data)
    }

    pub fn download(&self, t: &Tex) -> Option<Image> {
        let (w, h) = t.size();
        let r = self.read(t, Depth::Float);
        let data = self.finish(r)?;
        Some(Image { w, h, px: bytemuck::pod_collect_to_vec(&data) })
    }

    pub fn draw(&self, dst: &Tex, src: &Tex, p: &Placement, opacity: f32, mode: BlendMode) -> Tex {
        let (sw, sh) = src.size();
        if opacity <= 0.0 || p.zoom.0 <= 0.0 || p.zoom.1 <= 0.0 {
            return dst.clone();
        }
        if let Some((x, y)) = p.exact(sw, sh) {
            return self.pass("place", &[dst, src], &[x as f32, y as f32, opacity, mode as i32 as f32]);
        }
        let half = (p.size.0 / 2.0, p.size.1 / 2.0);
        let low = (-half.0 + p.crop[0] * p.size.0, -half.1 + p.crop[2] * p.size.1);
        let high = (half.0 - p.crop[1] * p.size.0, half.1 - p.crop[3] * p.size.1);
        if low.0 >= high.0 || low.1 >= high.1 {
            return dst.clone();
        }
        let (sin, cos) = p.degrees.to_radians().sin_cos();
        let k = (sw as f64 / p.size.0, sh as f64 / p.size.1);
        let taps = ((k.0 / p.zoom.0).max(k.1 / p.zoom.1).ceil() as usize).clamp(1, 4);
        let sign = |f: bool| if f { -1.0 } else { 1.0 };
        let v = [
            p.centre.0 + p.anchor.0, p.centre.1 + p.anchor.1, cos, sin, p.zoom.0, p.zoom.1, p.anchor.0, p.anchor.1,
            low.0, low.1, high.0, high.1, half.0, half.1, k.0, k.1, sign(p.flip.0), sign(p.flip.1), taps as f64,
            opacity as f64, mode as i32 as f64,
        ];
        self.pass("draw", &[dst, src], &v.map(|v| v as f32))
    }

    pub fn lerp(&self, a: &Tex, b: &Tex, t: f32) -> Tex {
        self.pass("mix", &[a, b], &[t])
    }

    /// One of the kernels made for nodes.
    pub fn node(&self, name: &'static str, inputs: &[&Tex], params: &[f32], size: (usize, usize)) -> Tex {
        self.pass_with(name, inputs, params, None, size)
    }

    pub fn blanking(&self, t: &Tex, bars: (f32, f32)) -> Tex {
        self.pass("blanking", &[t], &[bars.0, bars.1])
    }

    pub fn blur(&self, t: &Tex, sx: f64, sy: f64) -> Tex {
        let (w, h) = t.size();
        let mut now = t.clone();
        for (name, sigma, along, rows) in [("blur_x", sx, w, h), ("blur_y", sy, h, w)] {
            if sigma < 0.05 {
                continue;
            }
            let (whole, part) = box_of(sigma, along);
            let p = [whole as f32, part, 1.0 / (2.0 * whole as f32 + 1.0 + 2.0 * part)];
            for _ in 0..3 {
                let out = self.blank(w, h);
                self.encode(&mut self.waiting.lock(), name, &[&now], &p, None, &out, None, (rows as u32, 1));
                now = out;
            }
        }
        now
    }

    pub fn space(&self, t: &Tex, s: &SpaceTable) -> Tex {
        let (matrix, tables) = s.parts();
        let table = self.table(bytemuck::cast_slice(&tables));
        let mut p = vec![(tables.len() / 2) as f32, 0.0, 0.0, 0.0];
        p.extend(matrix.as_flattened());
        self.pass_with("space", &[t], &p, Some(&table), t.size())
    }

    /// `None` when the effect needs other frames; those are put together by the caller.
    pub fn effect(&self, t: &Tex, e: &Effect, frame: i64, fps: f64) -> Option<Tex> {
        use EffectKind::*;
        let v = |i: usize| e.at(i, frame) as f32;
        let (w, h) = t.size();
        let (wf, hf) = (w as f32, h as f32);
        let px = hf / 1080.0;
        let mut p = vec![frame as f32, fps as f32, 0.0, 0.0];
        p.extend((0..e.kind.params().len()).map(v));
        let run = |name, inputs: &[&Tex]| self.pass(name, inputs, &p);
        let one = |kind: usize, name| {
            let mut p = p.clone();
            p[2] = kind as f32;
            self.pass(name, &[t], &p)
        };
        let soft = |t: &Tex, s: f32| self.blur(t, s as f64, s as f64);
        Some(match e.kind {
            GaussianBlur => soft(t, v(0) * px / 2.0),
            DirectionalBlur => run("directional", &[t]),
            ZoomBlur => run("zoom_blur", &[t]),
            LensBlur => run("lens_blur", &[t]),
            TiltShift => {
                let s = v(0) * px / 2.0;
                run("tilt_shift", &[t, &soft(t, s * 0.4), &soft(t, s)])
            }
            Sharpen => run("sharpen", &[t, &soft(t, v(1) * px)]),
            Denoise => run("denoise", &[&run("ycc", &[t])]),
            Glow => {
                let light = self.pass("highlights", &[t], &[v(0), v(0) + 0.25]);
                let s = v(1) * px / 2.0;
                run("glow", &[t, &soft(&light, s * 0.35), &soft(&light, s)])
            }
            LightRays => run("rays", &[t, &self.pass("highlights", &[t], &[v(0), v(0) + 0.2])]),
            LensFlare => run("flare", &[t]),
            Vignette => run("vignette", &[t]),
            Invert => one(0, "colour"),
            BlackWhite => one(1, "colour"),
            Duotone => one(2, "colour"),
            ColorReplace => one(3, "colour"),
            ChannelMixer => one(4, "colour"),
            Posterize => one(5, "colour"),
            ColorSpace => self.space(t, &SpaceTable::new(v(0) as usize, v(1) as usize, v(2))),
            ChromaKey => {
                let k = self.spread(&run("chroma_key", &[t]), -v(4) * px);
                let r = v(5) * px;
                if r < 0.1 { k } else { run("soften", &[&k, &soft(&run("alpha", &[&k]), r / 2.0)]) }
            }
            LumaKey => run("luma_key", &[t]),
            Mosaic => {
                let b = (v(0) * px).max(1.0);
                let size = ((wf / b).ceil().max(1.0) as usize, (hf / b).ceil().max(1.0) as usize);
                let small = self.pass_with("blocks", &[t], &[b], None, size);
                self.pass_with("mosaic", &[&small], &[b], None, (w, h))
            }
            FilmGrain => run("grain", &[t]),
            Emboss => run("emboss", &[t]),
            EdgeDetect => run("edges", &[t]),
            Sketch => run("sketch", &[t, &soft(&run("grey", &[t]), v(0) * px)]),
            Halftone => run("halftone", &[t]),
            OldTv => run("old_tv", &[t, &soft(t, 8.0 * px)]),
            Vhs => {
                let (k, bleed) = (v(0), v(1) * px * v(0));
                let sharp = self.blur(t, (1.6 * px * k) as f64, 0.0);
                run("vhs", &[t, &sharp, &self.blur(t, (bleed * 0.6) as f64, (1.2 * px * k) as f64)])
            }
            Glitch => run("glitch", &[t]),
            FilmDamage => run("damage", &[t]),
            Letterbox => {
                let mut p = p.clone();
                (p[2], p[3]) = effects::bars(wf, hf, v(0));
                self.pass("letterbox", &[t], &p)
            }
            DropShadow => run("shadow", &[t, &soft(&run("alpha", &[t]), v(2) * px / 2.0)]),
            Outline => run("outline", &[t, &self.spread(t, v(0) * px)]),
            RoundCorners => run("corners", &[t]),
            ChromaticAberration => run("aberration", &[t]),
            LensDistortion => one(0, "warp"),
            Wave => one(1, "warp"),
            Ripple => one(2, "warp"),
            Swirl => one(3, "warp"),
            Bulge => one(4, "warp"),
            Mirror => one(5, "warp"),
            Kaleidoscope => one(6, "warp"),
            CornerPin => self.corner_pin(t, [(v(0), v(1)), (v(2), v(3)), (v(4), v(5)), (v(6), v(7))]),
            CameraShake => {
                let time = frame as f32 / fps.max(1.0) as f32;
                let (dx, dy, a, z) = effects::shake(time, v(0) * px, v(1), v(2), v(3) > 0.5, (wf, hf));
                self.pass("warp", &[t], &[0.0, 0.0, 8.0, 0.0, dx, dy, a, z])
            }
            Tile => one(9, "warp"),
            Strobe => {
                let (every, len) = ((v(0).round() as i64).max(1), v(1).round() as i64);
                if frame.rem_euclid(every) < len { run("strobe", &[t]) } else { t.clone() }
            }
            Echo | FrameBlend | Stutter => return None,
        })
    }

    pub fn corner_pin(&self, t: &Tex, q: [(f32, f32); 4]) -> Tex {
        let mut p = vec![0.0, 0.0, 7.0, 0.0];
        p.extend(effects::invert3(effects::square_to(q)));
        self.pass("warp", &[t], &p)
    }

    /// `a` and `b` added with factors, or the brighter of `a` and `b * kb`.
    pub fn add(&self, a: &Tex, b: &Tex, ka: f32, kb: f32, brighter: bool) -> Tex {
        self.pass("add", &[a, b], &[ka, kb, if brighter { 1.0 } else { 0.0 }])
    }

    pub fn scale(&self, a: &Tex, k: f32) -> Tex {
        self.pass("scale", &[a], &[k])
    }

    fn spread(&self, t: &Tex, by: f32) -> Tex {
        if by.abs() < 0.05 {
            return t.clone();
        }
        let (sigma, level, width) = effects::spread_of(by);
        let soft = self.blur(&self.pass("alpha", &[t], &[]), sigma, sigma);
        self.pass("spread", &[t, &soft], &[level, width])
    }

    pub fn transition(&self, kind: TransitionKind, t: f32, a: &Tex, b: &Tex) -> Tex {
        self.pass("transition", &[a, b], &[kind as i32 as f32, t])
    }

    pub fn generate(&self, g: &Generator, w: usize, h: usize, frame: i64, fps: f64) -> Option<Tex> {
        if g.kind == GeneratorKind::ColorBars {
            return None;
        }
        let mut p = vec![frame as f32, fps as f32, g.kind as i32 as f32, 0.0];
        p.extend((0..g.kind.params().len()).map(|i| g.at(i, frame) as f32));
        Some(self.pass_with("generate", &[], &p, None, (w, h)))
    }

    /// The key of a node. More than three drawn windows are left to the processor.
    fn key(&self, src: &Tex, n: &Node) -> Option<Tex> {
        let (w, h) = src.size();
        let paths: Vec<Tex> = n.draw_paths(w, h).into_iter().flatten().map(|i| self.upload(&i)).collect();
        if paths.len() > 3 {
            return None;
        }
        let mut key = self.empty.clone();
        let mut head = [n.shapes.len() as f32, 0.0, n.outside as u8 as f32, 0.0];
        if let Some(q) = &n.qualifier {
            let p = [
                q.hue, q.hue_width, q.hue_soft, q.sat_low, q.sat_high, q.sat_soft, q.lum_low, q.lum_high, q.lum_soft,
                q.clean_black, q.clean_white,
            ];
            key = self.pass("qualifier", &[src], &p);
            let s = (q.blur * h as f32 / 1080.0 / 2.0) as f64;
            key = self.blur(&key, s, s);
            head[1] = q.invert as u8 as f32;
            head[3] = 1.0;
        }
        let mut p = head.to_vec();
        let mut drawn = 0;
        for s in &n.shapes {
            let kind = match s.kind {
                WindowShape::Ellipse => 0,
                WindowShape::Rectangle => 1,
                WindowShape::Gradient => 2,
                WindowShape::Path => {
                    drawn += 1;
                    2 + drawn
                }
            };
            let soft = if s.kind == WindowShape::Gradient { s.half.1 * 2.0 * s.scale } else { s.soft };
            p.extend([
                kind as f32, s.centre.0, s.centre.1, s.half.0, s.half.1, s.sin_cos.0, s.sin_cos.1, s.scale, soft,
                s.opacity, s.round, s.invert as u8 as f32, s.combine as i32 as f32, 0.0, 0.0, 0.0,
            ]);
        }
        let mut inputs = vec![&key];
        inputs.extend(&paths);
        Some(self.pass_with("windows", &inputs, &p, None, (w, h)))
    }

    pub fn grade(&self, t: &Tex, program: &Program) -> Tex {
        let mut now = t.clone();
        for stage in &program.stages {
            let base = now.clone();
            let key_of = |n: &Node| {
                n.has_key().then(|| {
                    self.key(&base, n).unwrap_or_else(|| match self.download(&base) {
                        Some(i) => self.upload(&n.key(&i)),
                        None => self.empty.clone(),
                    })
                })
            };
            if let Some(n) = stage.iter().find(|n| n.show.is_some()) {
                let key = key_of(n).unwrap_or_else(|| self.solid(t.size().0, t.size().1, [1.0; 4]));
                return self.pass("shown", &[&now, &key], &[(n.show == Some(yc_core::Show::Key)) as u8 as f32]);
            }
            for (i, n) in stage.iter().enumerate() {
                let key = key_of(n);
                let mut work = base.clone();
                let h = t.size().1 as f64;
                if n.detail != 0.0 {
                    work = self.pass("detail", &[&work, &self.blur(&work, h * 0.012, h * 0.012)], &[n.detail]);
                }
                if n.crisp > 0.0 {
                    work = self.pass("crisp", &[&work, &self.blur(&work, h / 900.0, h / 900.0)], &[n.crisp]);
                }
                if n.soften > 0.0 {
                    work = self.blur(&work, n.soften as f64, n.soften as f64);
                }
                let on = |b: bool| b as u8 as f32;
                let mut p = vec![
                    on(n.colour), on(i > 0), on(n.join == yc_core::Join::Layer), n.blend as i32 as f32, n.gain,
                    on(key.is_some()), n.boost, on(n.has_hue),
                ];
                p.extend(n.matrix.as_flattened());
                p.resize(29, 0.0);
                let mut table: Vec<f32> = Vec::with_capacity(17_000);
                for part in [&n.tone, &n.curves, &n.hue] {
                    table.extend(part.as_flattened());
                }
                if let Some((cube, mix)) = &n.lut {
                    p[20] = *mix;
                    p[21] = cube.size as f32;
                    p[22] = on(cube.one_d);
                    p[23..26].copy_from_slice(&cube.min);
                    p[26..29].copy_from_slice(&cube.max);
                    table.extend(cube.data.as_flattened());
                }
                let table = self.table(bytemuck::cast_slice(&table));
                now = self.pass_with(
                    "grade",
                    &[&now, &base, key.as_ref().unwrap_or(&self.empty), &work],
                    &p,
                    Some(&table),
                    t.size(),
                );
            }
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Moment;
    use crate::{grade, transitions};
    use std::sync::OnceLock;
    use yc_core::{Combine, Curve, Grade, HueCurve, Join, Lut, ParamId, PathPoint, Qualifier};

    /// Tests run on any adapter, also on one that is only software.
    fn gpu() -> Option<&'static Gpu> {
        static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
        let g = GPU.get_or_init(|| match Gpu::new(true, false) {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("NOT TESTED: {e}");
                None
            }
        });
        g.as_ref()
    }

    fn picture(w: usize, h: usize, seed: f32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / h as f32 * 6.0, y as f32 / h as f32 * 6.0);
            let c = |i: f32| ((effects::clouds(u + i * 7.0, v + seed, i, 3.0) - 0.5) * 1.8 + 0.5).clamp(0.0, 1.0);
            [c(1.0), c(2.0), c(3.0), 1.0]
        })
    }

    /// A shape with soft edges on nothing.
    fn cutout(w: usize, h: usize) -> Image {
        let p = picture(w, h, 3.0);
        Image::from_fn(w, h, |x, y| {
            let d = (x as f32 - w as f32 / 2.0).hypot(y as f32 - h as f32 / 2.0) / h as f32;
            let a = 1.0 - smooth(0.25, 0.35, d);
            p.at(x, y).map(|v| v * a)
        })
    }

    /// Mean and largest difference.
    fn apart(a: &Image, b: &Image) -> (f32, f32) {
        assert_eq!((a.w, a.h), (b.w, b.h));
        let d: Vec<f32> = a.px.iter().flatten().zip(b.px.iter().flatten()).map(|(a, b)| (a - b).abs()).collect();
        (d.iter().sum::<f32>() / d.len() as f32, d.iter().copied().fold(0.0, f32::max))
    }

    fn same(what: &str, g: &Gpu, t: &Tex, cpu: &Image) {
        let got = g.download(t).expect("the card works");
        let (mean, most) = apart(&got, cpu);
        // Single pixels may differ where a formula jumps, as at the edge of a block.
        assert!(mean < 0.0012, "{what}: {mean} on average, {most} at most");
    }

    #[test]
    fn pictures_go_there_and_back() {
        let Some(g) = gpu() else { return };
        eprintln!("tested on {}", g.name());
        let i = cutout(67, 41);
        same("float", g, &g.upload(&i), &i);
        for deep in [false, true] {
            let data = if deep { i.to_bytes16(true) } else { i.to_straight8() };
            let f = Frame { w: 67, h: 41, deep, data };
            same("frame", g, &g.frame(&f), &Image::from_frame(&f));
        }
        let full = picture(67, 41, 0.0);
        let t = g.upload(&full);
        let r = (g.read(&t, Depth::Eight), g.read(&t, Depth::Sixteen));
        let (a, b) = (g.finish(r.0).unwrap(), full.to_picture().data);
        assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 1));
        let (a, b) = (g.finish(r.1).unwrap(), full.to_bytes16(false));
        let v = |d: &[u8]| d.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>();
        assert!(v(&a).iter().zip(v(&b)).all(|(a, b)| a.abs_diff(b) < 48), "16-bit floats keep 11 bits");
    }

    #[test]
    fn drawing_is_the_same() {
        let Some(g) = gpu() else { return };
        let (back, src) = (cutout(96, 54), picture(80, 60, 5.0));
        let full = Placement::full(96, 54);
        let places = [
            full,
            Placement { size: (80.0, 60.0), centre: (45.0, 28.0), ..full },
            Placement { degrees: 33.0, zoom: (0.6, 0.8), ..full },
            Placement { crop: [0.1, 0.2, 0.0, 0.3], flip: (true, false), anchor: (10.0, -4.0), degrees: -12.0, ..full },
            Placement { zoom: (0.21, 0.21), centre: (20.3, 11.7), ..full },
        ];
        let (b, s) = (g.upload(&back), g.upload(&src));
        for (i, p) in places.iter().enumerate() {
            let mut want = back.clone();
            draw(&mut want, &src, p, 0.8, BlendMode::Normal);
            same(&format!("place {i}"), g, &g.draw(&b, &s, p, 0.8, BlendMode::Normal), &want);
        }
        for m in BlendMode::ALL {
            let mut want = back.clone();
            draw(&mut want, &src, &places[1], 0.7, m);
            same(&format!("{m:?}"), g, &g.draw(&b, &s, &places[1], 0.7, m), &want);
        }
        for (sx, sy) in [(0.7, 0.7), (3.0, 0.0), (0.0, 12.5), (40.0, 40.0)] {
            let mut want = back.clone();
            blur_xy(&mut want, sx, sy);
            same(&format!("blur {sx} {sy}"), g, &g.blur(&b, sx, sy), &want);
        }
    }

    #[test]
    fn every_effect_is_the_same() {
        let Some(g) = gpu() else { return };
        let mut wrong = Vec::new();
        let mut check = |what: String, t: &Tex, want: &Image| {
            let (mean, most) = apart(&g.download(t).expect("the card works"), want);
            if mean >= 0.0012 {
                wrong.push(format!("{what}: {mean} on average, {most} at most"));
            }
        };
        for (n, img) in [("full", picture(160, 90, 1.0)), ("cut out", cutout(160, 90))] {
            let t = g.upload(&img);
            for k in EffectKind::ALL {
                let mut e = Effect::new(*k);
                if *k == EffectKind::ColorSpace {
                    e.values[0].base = 5.0;
                }
                if *k == EffectKind::ChromaKey {
                    e.values[4].base = 8.0;
                    e.values[5].base = 6.0;
                }
                for frame in [0, 7] {
                    let Some(got) = g.effect(&t, &e, frame, 25.0) else { continue };
                    let want = effects::apply(&img, &e, &mut Moment { frame, fps: 25.0, other: &mut |_| None });
                    check(format!("{k:?} {n} {frame}"), &got, &want);
                }
            }
        }
        for k in GeneratorKind::ALL {
            let e = Generator::new(*k);
            if let Some(got) = g.generate(&e, 160, 90, 9, 25.0) {
                check(format!("{k:?}"), &got, &effects::generate(&e, 160, 90, 9, 25.0));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn every_transition_is_the_same() {
        let Some(g) = gpu() else { return };
        let (a, b) = (picture(160, 90, 1.0), cutout(160, 90));
        let (ta, tb) = (g.upload(&a), g.upload(&b));
        for k in TransitionKind::VIDEO {
            for t in [0.1, 0.45, 0.8] {
                same(&format!("{k:?} at {t}"), g, &g.transition(*k, t, &ta, &tb), &transitions::mix(*k, t, &a, &b));
            }
        }
    }

    #[test]
    fn grades_are_the_same() {
        let Some(g) = gpu() else { return };
        let img = picture(160, 90, 2.0);
        let t = g.upload(&img);
        let check = |what: &str, grade: &Grade| {
            let p = Program::of(grade, 0, img.w, img.h).unwrap();
            let mut want = img.clone();
            grade::apply(&mut want, &p);
            same(what, g, &g.grade(&t, &p), &want);
        };
        let mut a = Grade::default();
        for (id, v) in [
            (ParamId::LiftB, 0.05), (ParamId::GammaY, 0.1), (ParamId::GainR, 1.2), (ParamId::MidG, 0.04), (ParamId::HighY, -0.05),
            (ParamId::Temperature, 15.0), (ParamId::Saturation, 1.3), (ParamId::Hue, 12.0), (ParamId::Boost, 40.0),
        ] {
            a.node_mut(0).params.set(id, 0, v);
        }
        check("wheels", &a);
        a.node_mut(0).curves[0].insert(0.4, 0.3);
        a.node_mut(0).hue[HueCurve::HueVsHue as usize] = Curve { points: vec![(0.0, 0.5), (0.3, 0.6), (0.7, 0.4), (1.0, 0.5)] };
        a.node_mut(0).hue[HueCurve::LumVsSat as usize] = Curve { points: vec![(0.0, 0.2), (1.0, 0.7)] };
        check("curves", &a);
        for (id, v) in [(ParamId::MidDetail, 60.0), (ParamId::Crisp, 40.0), (ParamId::Soften, 5.0)] {
            a.node_mut(0).params.set(id, 0, v);
        }
        check("detail", &a);
        let n = a.node_mut(0);
        n.qualifier = Some(Qualifier { blur: 12.0, ..Qualifier::around(0.6, 0.5, 0.5) });
        check("qualifier", &a);
        for s in [WindowShape::Ellipse, WindowShape::Rectangle, WindowShape::Gradient, WindowShape::Path] {
            let n = a.node_mut(0);
            n.qualifier = None;
            let i = n.new_window(s);
            n.windows[i].values[4].base = 20.0;
            n.windows[i].combine = if i % 2 == 1 { Combine::Subtract } else { Combine::Add };
            n.windows[i].invert = i == 2;
            if s == WindowShape::Path {
                n.windows[i].path.points = [(-0.3, -0.2), (0.4, -0.3), (0.1, 0.35)].map(|p| PathPoint::corner(p.0, p.1)).to_vec();
            }
            check(&format!("window {s:?}"), &a);
        }
        for s in [yc_core::Show::Selection, yc_core::Show::Key] {
            a.node_mut(0).show = Some(s);
            check("selection", &a);
        }
        a.node_mut(0).show = None;
        let i = a.add(0, Join::Parallel);
        a.nodes[i].params.set(ParamId::OffsetG, 0, 0.1);
        let i = a.add(i, Join::Layer);
        a.nodes[i].params.set(ParamId::OffsetR, 0, 0.1);
        a.nodes[i].params.set(ParamId::KeyGain, 0, 0.4);
        a.nodes[i].blend = BlendMode::Screen;
        let i = a.add(i, Join::Serial);
        let path = std::env::temp_dir().join(format!("yc-gpu-{}.cube", std::process::id()));
        std::fs::write(&path, crate::Cube::bake("t", 17, |c| [c[1], c[2] * c[2], 1.0 - c[0]])).unwrap();
        a.nodes[i].lut = Some(Lut { path: path.clone(), mix: 0.8 });
        check("nodes and a table", &a);
        let _ = std::fs::remove_file(path);
    }
}
