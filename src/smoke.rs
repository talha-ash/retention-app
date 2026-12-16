use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use iced::Rectangle;
use iced::wgpu;
use iced::widget::shader::{self, Viewport};

use retention_popup::Grade;

pub const PAD: f32 = 128.0;
const HALO_DENSITY: f32 = 1.2;

#[derive(Clone, Copy)]
pub enum Smoke {
    Halo {
        time: f32,
        last_grade: Option<Grade>,
    },
    Vein {
        time: f32,
        lane: usize,
    },
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Halo { last_grade: Option<Grade> },
    Vein { lane: usize },
}

#[derive(Debug)]
pub struct Primitive {
    time: f32,
    kind: Kind,
    slot: Mutex<Option<Arc<Slot>>>,
}

#[derive(Debug)]
struct Slot {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    vertices: wgpu::Buffer,
    pool: Vec<Arc<Slot>>,
    live: Vec<Arc<Slot>>,
    drawn: AtomicBool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    time: f32,
    pad: f32,
    resolution: [f32; 2],
    deep: [f32; 3],
    _deep_align: f32,
    bright: [f32; 3],
    _bright_align: f32,
    mode: f32,
    origin: f32,
    density: f32,
    bounds_x: f32,
}

const _: () = assert!(std::mem::offset_of!(Uniforms, deep) == 16);
const _: () = assert!(std::mem::offset_of!(Uniforms, bright) == 32);
const _: () = assert!(std::mem::offset_of!(Uniforms, mode) == 48);
const _: () = assert!(std::mem::offset_of!(Uniforms, origin) == 52);
const _: () = assert!(std::mem::offset_of!(Uniforms, density) == 56);
const _: () = assert!(std::mem::offset_of!(Uniforms, bounds_x) == 60);
const _: () = assert!(std::mem::size_of::<Uniforms>() == 64);

fn colors(grade: Option<Grade>) -> ([f32; 3], [f32; 3]) {
    match grade {
        None => ([0.16, 0.38, 0.92], [0.72, 0.92, 1.0]),
        Some(Grade::Again) => ([0.72, 0.14, 0.16], [1.0, 0.55, 0.48]),
        Some(Grade::Hard) => ([0.86, 0.42, 0.08], [1.0, 0.78, 0.40]),
        Some(Grade::Good) => ([0.10, 0.52, 0.30], [0.58, 0.94, 0.70]),
        Some(Grade::Easy) => ([0.72, 0.58, 0.08], [1.0, 0.92, 0.55]),
    }
}

pub fn lane(index: usize) -> ([f32; 3], [f32; 3]) {
    match index % 6 {
        0 => colors(None),
        1 => colors(Some(Grade::Good)),
        2 => colors(Some(Grade::Again)),
        3 => colors(Some(Grade::Easy)),
        4 => ([0.45, 0.22, 0.82], [0.78, 0.62, 1.0]),
        _ => ([0.05, 0.55, 0.62], [0.55, 0.95, 0.95]),
    }
}

impl Slot {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("smoke-uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("smoke-bind"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            uniform,
            bind_group,
        }
    }
}

impl shader::Program<super::Message> for Smoke {
    type State = ();
    type Primitive = Primitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: iced::mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        let (time, kind) = match *self {
            Smoke::Halo { time, last_grade } => (time, Kind::Halo { last_grade }),
            Smoke::Vein { time, lane } => (time, Kind::Vein { lane }),
        };
        Primitive {
            time,
            kind,
            slot: Mutex::new(None),
        }
    }
}

impl Primitive {
    fn uniforms(&self, bounds: &Rectangle) -> Uniforms {
        let (deep, bright, mode, density) = match self.kind {
            Kind::Halo { last_grade } => {
                let (deep, bright) = colors(last_grade);
                (deep, bright, 0.0, HALO_DENSITY)
            }
            Kind::Vein { lane: index } => {
                let (deep, bright) = lane(index);
                (deep, bright, 1.0, 1.0)
            }
        };
        Uniforms {
            time: self.time,
            pad: PAD,
            resolution: [bounds.width, bounds.height],
            deep,
            _deep_align: 0.0,
            bright,
            _bright_align: 0.0,
            mode,
            origin: bounds.y,
            density,
            bounds_x: bounds.x,
        }
    }

    fn take_slot(&self, pipeline: &mut Pipeline, device: &wgpu::Device) -> Arc<Slot> {
        if pipeline.drawn.swap(false, Ordering::Relaxed) {
            pipeline.pool.append(&mut pipeline.live);
        }
        let slot = pipeline
            .pool
            .pop()
            .unwrap_or_else(|| Arc::new(Slot::new(device, &pipeline.bind_layout)));
        pipeline.live.push(Arc::clone(&slot));
        slot
    }
}

impl shader::Primitive for Primitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &Viewport,
    ) {
        let slot = self.take_slot(pipeline, device);
        let uniforms = self.uniforms(bounds);
        queue.write_buffer(&slot.uniform, 0, bytemuck::bytes_of(&uniforms));
        *self.slot.lock().expect("smoke slot") = Some(slot);
    }

    fn draw(&self, pipeline: &Self::Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(slot) = self.slot.lock().expect("smoke slot").clone() else {
            return true;
        };
        pipeline.drawn.store(true, Ordering::Relaxed);
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &slot.bind_group, &[]);
        pass.set_vertex_buffer(0, pipeline.vertices.slice(..));
        pass.draw(0..6, 0..1);
        true
    }
}

impl shader::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("smoke"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smoke-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        // clip x, clip y, uv x, uv y. Two triangles, uv origin at the top left.
        let vertex_data: [[f32; 4]; 6] = [
            [-1.0, -1.0, 0.0, 1.0],
            [1.0, -1.0, 1.0, 1.0],
            [-1.0, 1.0, 0.0, 0.0],
            [-1.0, 1.0, 0.0, 0.0],
            [1.0, -1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 0.0],
        ];
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("smoke-vertices"),
            size: std::mem::size_of_val(&vertex_data) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        vertices
            .slice(..)
            .get_mapped_range_mut()
            .copy_from_slice(bytemuck::bytes_of(&vertex_data));
        vertices.unmap();

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("smoke-pipeline-layout"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("smoke-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 8,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            bind_layout,
            vertices,
            pool: Vec::new(),
            live: Vec::new(),
            drawn: AtomicBool::new(false),
        }
    }

    fn trim(&mut self) {
        // Draws for this frame are already recorded. The next prepare returns
        // the slots, including when every strip was clipped and draw never ran.
        self.drawn.store(true, Ordering::Relaxed);
    }
}

const SHADER: &str = r#"
struct Uniforms {
    time: f32,
    pad: f32,
    resolution: vec2<f32>,
    deep: vec3<f32>,
    _deep_align: f32,
    bright: vec3<f32>,
    _bright_align: f32,
    mode: f32,
    origin: f32,
    density: f32,
    bounds_x: f32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>) -> VsOut {
    var out: VsOut;
    out.clip = vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn hash2(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(
        dot(p, vec2<f32>(127.1, 311.7)),
        dot(p, vec2<f32>(269.5, 183.3)),
    );
    return fract(sin(q) * 43758.5453) * 2.0 - 1.0;
}

// Gradient noise. Value noise was leaving a visible grid of soft blocks.
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let n00 = dot(hash2(i), f);
    let n10 = dot(hash2(i + vec2<f32>(1.0, 0.0)), f - vec2<f32>(1.0, 0.0));
    let n01 = dot(hash2(i + vec2<f32>(0.0, 1.0)), f - vec2<f32>(0.0, 1.0));
    let n11 = dot(hash2(i + vec2<f32>(1.0, 1.0)), f - vec2<f32>(1.0, 1.0));
    return mix(mix(n00, n10, u.x), mix(n01, n11, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        v = v + a * noise(q);
        q = q * 2.02 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return v;
}

// Two warps so the wisps curl instead of sitting in cells.
fn smoke(p: vec2<f32>) -> f32 {
    let q = vec2<f32>(
        fbm(p),
        fbm(p + vec2<f32>(5.2, 1.3)),
    );
    let r = vec2<f32>(
        fbm(p + 1.9 * q + vec2<f32>(1.7, 9.2)),
        fbm(p + 1.9 * q + vec2<f32>(8.3, 2.8)),
    );
    return fbm(p + 1.6 * r) * 0.5 + 0.5;
}

fn field(flow: vec2<f32>, t: f32) -> vec2<f32> {
    let n = smoke(flow);
    let fine = smoke(flow * 1.8 - vec2<f32>(t * 0.05, t * 0.08) + vec2<f32>(3.1, 2.4));
    return vec2<f32>(n, fine);
}

fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = (in.uv - vec2<f32>(0.5, 0.5)) * u.resolution;
    let t = u.time;
    let drift = vec2<f32>(t * 0.07, -t * 0.04);

    var n: f32;
    var fine: f32;
    var alpha: f32;
    if (u.mode < 0.5) {
        let sample = field(px / 46.0 + drift, t);
        n = sample.x;
        fine = sample.y;
        let half = u.resolution * 0.5 - vec2<f32>(u.pad, u.pad);
        let d = sd_box(px, half, 22.0);

        // Soft plume outside the card. Fade to nothing before the layer edge,
        // or the compositor clips the haze into a hard square.
        let falloff = exp(-max(d, 0.0) / 34.0);
        let outside = smoothstep(-2.0, 16.0, d);
        let inside_pad = smoothstep(u.pad, 14.0, d);
        let edge = u.resolution * 0.5 - abs(px);
        let frame = smoothstep(0.0, 48.0, min(edge.x, edge.y));
        let body = smoothstep(0.30, 0.66, n);
        let thread = smoothstep(0.55, 0.82, fine);
        alpha = falloff * outside * inside_pad * frame * (body * 0.62 + thread * 0.38);
        alpha = clamp(alpha, 0.0, 0.75) * u.density;
    } else {
        let sample = field((px + vec2<f32>(u.bounds_x, u.origin)) / 46.0 + drift, t);
        n = sample.x;
        fine = sample.y;
        let edge = u.resolution * 0.5 - abs(px);
        let soft = smoothstep(0.0, 1.0, min(edge.x, edge.y));
        let body = smoothstep(0.30, 0.66, n);
        let thread = smoothstep(0.55, 0.82, fine);
        // A thin strip needs a colored core. The wisps ride on top of it.
        alpha = min(0.62 + body * 0.22 + thread * 0.16, 0.95) * soft;
    }

    let col = mix(u.deep, u.bright, clamp(fine, 0.0, 1.0));
    return vec4<f32>(col, alpha);
}
"#;

#[cfg(test)]
mod tests {
    use retention_popup::Grade;

    use super::{colors, lane};

    #[test]
    fn smoke_colors_follow_the_last_grade() {
        assert_eq!(colors(None), ([0.16, 0.38, 0.92], [0.72, 0.92, 1.0]));
        assert_eq!(
            colors(Some(Grade::Again)),
            ([0.72, 0.14, 0.16], [1.0, 0.55, 0.48])
        );
        assert_eq!(
            colors(Some(Grade::Hard)),
            ([0.86, 0.42, 0.08], [1.0, 0.78, 0.40])
        );
        assert_eq!(
            colors(Some(Grade::Good)),
            ([0.10, 0.52, 0.30], [0.58, 0.94, 0.70])
        );
        assert_eq!(
            colors(Some(Grade::Easy)),
            ([0.72, 0.58, 0.08], [1.0, 0.92, 0.55])
        );
    }

    #[test]
    fn smoke_lanes_cycle_and_stay_apart() {
        assert_eq!(lane(0), colors(None));
        assert_eq!(lane(1), colors(Some(Grade::Good)));
        assert_eq!(lane(2), colors(Some(Grade::Again)));
        assert_eq!(lane(3), colors(Some(Grade::Easy)));
        assert_eq!(lane(4), ([0.45, 0.22, 0.82], [0.78, 0.62, 1.0]));
        assert_eq!(lane(5), ([0.05, 0.55, 0.62], [0.55, 0.95, 0.95]));
        assert_eq!(lane(6), lane(0));

        for left in 0..6 {
            for right in (left + 1)..6 {
                let (a, _) = lane(left);
                let (b, _) = lane(right);
                let distance =
                    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                assert!(
                    distance >= 0.25,
                    "lane {left} and {right} deep colors are {distance} apart"
                );
            }
        }
    }

    #[test]
    fn smoke_shader_is_valid_wgsl() {
        let module = iced::wgpu::naga::front::wgsl::parse_str(super::SHADER).expect("parse smoke");
        iced::wgpu::naga::valid::Validator::new(
            iced::wgpu::naga::valid::ValidationFlags::all(),
            iced::wgpu::naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .expect("validate smoke");
    }
}
