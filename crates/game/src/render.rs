//! Draws a frame with the graphics card: sky, ships, glows, then the glow
//! around bright parts, and the interface on top.

use std::sync::Arc;

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::parts::PARTS;
use battle_core::parts::Model;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::lamps::{Aboard, Block, Job, Keeper, SHADOWS};
use crate::mesh::frigates::big_ship;
use crate::mesh::pieces::MESHES as PIECES;
use crate::mesh::displays::{Display, SHEET};
use crate::mesh::{self, Vertex};

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const BLOOM_LEVELS: usize = 5;
const NEAR: f32 = 0.5;
/// Width of a shadow map.
const SHADOW_SIZE: u32 = 1024;
/// Between what the shadow maps read: what the graphics card asks for.
const JOB_SIZE: u64 = 256;
const SHEET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Also in `Holes`.
const HOLES: usize = 24;

#[derive(Clone, Copy)]
pub struct Camera {
    pub pos: Vec3,
    pub rot: Quat,
    /// Vertical field of view, in radians.
    pub fov: f32,
}

impl Camera {
    /// Where a point falls on a screen of this size; None if behind.
    pub fn on_screen(&self, p: Vec3, size: [f32; 2]) -> Option<[f32; 2]> {
        let v = self.rot.conjugate().rotate(p - self.pos);
        if v.z < NEAR {
            return None;
        }
        let f = 1.0 / (self.fov * 0.5).tan();
        Some([size[0] * 0.5 + v.x / v.z * f * size[1] * 0.5, size[1] * 0.5 - v.y / v.z * f * size[1] * 0.5])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct ShipInstance {
    pub place: [f32; 4],
    pub rot: [f32; 4],
    pub tint: [f32; 4],
    pub state: [f32; 4],
    /// For the hull of a frigate, see `Ship` in the shaders.
    pub hull: [f32; 4],
}

/// A black hole. Light bends around it, see `lens` in the shaders.
#[derive(Clone, Copy)]
pub struct Hole {
    /// From the camera.
    pub at: Vec3,
    /// Of its shadow.
    pub radius: f32,
    /// What turns around the hole is flat across this.
    pub axis: Vec3,
    pub side: Vec3,
    /// How bright the matter turning around it is, 0 for none.
    pub disc: f32,
    pub ring: f32,
    /// It bends light this far from it at most, in metres.
    pub reach: f32,
    pub color: [f32; 3],
}

/// Space folded around a ship: a ball in which everything seen is drawn in
/// towards the middle. Or a ripple of it, which only shakes what it passes.
#[derive(Clone, Copy)]
pub struct Bubble {
    /// From the camera.
    pub at: Vec3,
    pub radius: f32,
    /// How far things are drawn in, 0 to 1. For a ripple, how strong it is.
    pub pinch: f32,
    /// Light of its edge.
    pub glow: f32,
    pub color: [f32; 3],
    pub ripple: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Glow {
    pub from: [f32; 4],
    pub to: [f32; 4],
    pub color: [f32; 4],
}

/// Meshes of the inside of a frigate.
const INSIDE: usize = mesh::bridge::MESHES + mesh::rooms::MESHES;

/// Things to draw together. Positions are relative to the camera.
/// A list for each piece that ships break into.
pub struct Pieces(pub [Vec<ShipInstance>; PIECES]);

impl Default for Pieces {
    fn default() -> Pieces {
        Pieces(std::array::from_fn(|_| Vec::new()))
    }
}

#[derive(Default)]
pub struct Layer {
    pub fighters: Vec<ShipInstance>,
    /// Big ships, by `Model`.
    pub frigates: [Vec<ShipInstance>; BIG],
    /// The player's fighter from inside, in the order of `mesh::cockpit::meshes`.
    pub cockpit: [Vec<ShipInstance>; 4],
    /// The bridge of a frigate around the camera and its crew, in the order of
    /// `mesh::bridge::meshes`, then its rooms, in that of `mesh::rooms::meshes`.
    pub bridge: [Vec<ShipInstance>; INSIDE],
    /// Parts of turrets, in the order of `mesh::turrets`.
    pub turrets: [Vec<ShipInstance>; 4],
    /// Around the black holes of frigates, see `mesh::core_ring`.
    pub rings: Vec<ShipInstance>,
    /// Of ships that have broken up, in the order of `mesh::pieces::all`.
    pub pieces: Pieces,
    pub glows: Vec<Glow>,
}

/// The world as seen through folded space, see `bend` in the shaders.
#[derive(Clone, Copy)]
pub struct Fold {
    /// All of it draws in towards this direction.
    pub to: Vec3,
    /// See `battle::Journey`.
    pub mouth: f32,
    pub plane: f32,
    /// How far the player has gone in the other place, and how fast they go there,
    /// 0 to 1.
    pub gone: f32,
    pub pace: f32,
}

impl Default for Fold {
    fn default() -> Fold {
        Fold { to: Vec3::FORWARD, mouth: 1.0, plane: 0.0, gone: 0.0, pace: 0.0 }
    }
}

/// Everything to draw.
#[derive(Default)]
pub struct Frame {
    pub world: Layer,
    /// What is around the player, whatever happens to space outside: it comes
    /// before all the rest, and nothing bends it.
    pub near: Layer,
    pub fold: Fold,
    /// The ship whose inside is drawn.
    pub aboard: Option<Aboard>,
    /// Holograms, over what is near: big ships by `Model`, fighters, then each
    /// `Display`. `tint` is their colour and how bright they are. A ship says in
    /// `state` which of `systems` it shows, then how much of its hull is left.
    pub holos: [Vec<ShipInstance>; HOLOS],
    /// How much is left of each part, for two ships.
    pub systems: [[f32; PARTS]; 2],
    /// The shield of a frigate where something hits it: `tint` is its colour
    /// and how fresh the hit is, `state` where it is and how far it spreads.
    pub shields: [Vec<ShipInstance>; BIG],
    pub holes: Vec<Hole>,
    pub bubbles: Vec<Bubble>,
    /// 0 to 1: how red the edges of the screen are.
    pub hurt: f32,
    pub seconds: f32,
}

/// How many shapes of big ships there are.
const BIG: usize = Model::ALL.len();
/// Those, and the fighter.
pub const MODELS: usize = BIG + 1;
pub const HOLOS: usize = MODELS + Display::ALL.len();

pub struct Ui {
    pub shapes: Vec<egui::ClippedPrimitive>,
    /// The sheet of `mesh::displays`; empty to leave it as it is.
    pub sheet: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

struct Mesh {
    vertices: wgpu::Buffer,
    count: u32,
}

/// A buffer that is made larger when needed.
struct Instances {
    buffer: wgpu::Buffer,
    /// Those of the world come first, then the near ones.
    world: u32,
    len: u32,
}

impl Instances {
    fn new(device: &wgpu::Device) -> Instances {
        Instances { buffer: Self::allocate(device, 4096), world: 0, len: 0 }
    }
    fn allocate(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    fn fill<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &[T], near: &[T]) {
        let (first, then): (&[u8], &[u8]) = (bytemuck::cast_slice(world), bytemuck::cast_slice(near));
        let size = (first.len() + then.len()) as u64;
        if size > self.buffer.size() {
            self.buffer = Self::allocate(device, size.next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, first);
        queue.write_buffer(&self.buffer, first.len() as u64, then);
        (self.world, self.len) = (world.len() as u32, (world.len() + near.len()) as u32);
    }
    fn of(&self, near: bool) -> std::ops::Range<u32> {
        if near { self.world..self.len } else { 0..self.world }
    }
}

/// Images whose size follows the window's.
struct Targets {
    color: wgpu::TextureView,
    resolved: wgpu::TextureView,
    /// The scene once black holes have bent its light.
    bent: wgpu::TextureView,
    lens: wgpu::BindGroup,
    /// What is near, alone, and how much of each point it covers.
    near: wgpu::TextureView,
    near_input: wgpu::BindGroup,
    depth: wgpu::TextureView,
    bloom: Vec<wgpu::TextureView>,
    /// Reads the scene, then each bloom level; the last one is for `finish`.
    inputs: Vec<wgpu::BindGroup>,
    finish: wgpu::BindGroup,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// For the world, then for what is near.
    scenes: [(wgpu::Buffer, wgpu::BindGroup); 2],
    effect_buffer: wgpu::Buffer,
    holes_buffer: wgpu::Buffer,
    post_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sky: wgpu::RenderPipeline,
    ships: wgpu::RenderPipeline,
    near_ships: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
    shield_glow: wgpu::RenderPipeline,
    lens: wgpu::RenderPipeline,
    first_down: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    targets: Targets,
    fighter: Mesh,
    cockpit: [(Mesh, Instances); 4],
    holo: wgpu::RenderPipeline,
    holos: [Instances; HOLOS],
    panes: [Mesh; Display::ALL.len()],
    systems: wgpu::Buffer,
    sheet: wgpu::TextureView,
    sheet_painter: egui_wgpu::Renderer,
    fighter_instances: Instances,
    /// By `Model`, with their shields after them.
    frigates: [(Mesh, Instances); BIG],
    shields: [(Mesh, Instances); BIG],
    bridge: [(Mesh, Instances); INSIDE],
    turrets: [(Mesh, Instances); 4],
    rings: (Mesh, Instances),
    pieces: [(Mesh, Instances); PIECES],
    glow_instances: Instances,
    egui: egui_wgpu::Renderer,
    /// The lamps of the ship the player is in, and their shadows.
    keeper: Keeper,
    /// False on computers that have trouble with them.
    pub shadows: bool,
    aboard_buffer: wgpu::Buffer,
    aboard_group: wgpu::BindGroup,
    jobs_buffer: wgpu::Buffer,
    jobs_group: wgpu::BindGroup,
    shadow: wgpu::RenderPipeline,
    shadow_maps: Vec<wgpu::TextureView>,
    /// Where each room is in the mesh of the rooms, by `Model`.
    ranges: [Vec<std::ops::Range<u32>>; BIG],
    pub card: String,
    /// The last picture drawn, for films.
    #[cfg(feature = "film")]
    pub picture: Vec<u8>,
}

/// For colours already multiplied by how much they cover.
const OVER: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent::OVER,
};

const ADD: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    // Light has no distance of its own, see `lens`.
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};

pub fn sun() -> Vec3 {
    vec3(0.55, 0.42, 0.38).normalized_or(Vec3::FORWARD)
}

struct Gpu {
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    /// Tries each way of reaching the graphics card until one works. Drawing
    /// without a card, which is very slow, comes last.
    fn open(window: &Arc<Window>) -> Result<Gpu, String> {
        let allowed = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all());
        let kinds = [wgpu::Backends::VULKAN, wgpu::Backends::DX12, wgpu::Backends::METAL, wgpu::Backends::GL];
        let mut errors = Vec::new();
        for software in [false, true] {
            for kind in kinds.into_iter().filter(|k| allowed.contains(*k)) {
                match Self::open_with(window, kind, software) {
                    Ok(gpu) => return Ok(gpu),
                    Err(why) => errors.push(format!("{kind:?} : {why}")),
                }
            }
        }
        Err(errors.join("\n"))
    }

    fn open_with(window: &Arc<Window>, backends: wgpu::Backends, software: bool) -> Result<Gpu, String> {
        let mut description = wgpu::InstanceDescriptor::new_without_display_handle();
        description.backends = backends;
        let instance = wgpu::Instance::new(description);
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        if !software && adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return Err("pas de carte graphique".into());
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        Ok(Gpu { surface, adapter, device, queue })
    }
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Result<Renderer, String> {
        let size = window.inner_size();
        let Gpu { surface, adapter, device, queue } = Gpu::open(&window)?;
        let info = adapter.get_info();
        let card = format!("{} ({:?})", info.name, info.backend);

        let caps = surface.get_capabilities(&adapter);
        // The interface library expects to write already-converted colours.
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("cette carte graphique ne peut pas afficher dans la fenêtre")?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        #[cfg(feature = "film")]
        {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
            config.present_mode = wgpu::PresentMode::AutoNoVsync;
        }
        surface.configure(&device, &config);

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shaders"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampling = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[uniform(0), uniform(5), picture(6), sampling(7)],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                picture(0),
                sampling(1),
                picture(2),
                uniform(3),
                uniform(4),
            ],
        });
        let buffer = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let effect_buffer = buffer(16);
        let holes_buffer = buffer(16 + 64 * HOLES as u64);
        let systems = buffer(8 * PARTS as u64);
        let sheet = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("sheet"),
                size: wgpu::Extent3d { width: SHEET[0] as u32, height: SHEET[1] as u32, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SHEET_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let scenes = [(); 2].map(|_| {
            let scene = buffer(128);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene"),
                layout: &scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: scene.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: systems.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&sheet) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            });
            (scene, group)
        });

        // The rooms of a ship and the shadows in them.
        let aboard_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aboard"),
            entries: &[
                uniform(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
            ],
        });
        // While these are drawn.
        let jobs_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadows"),
            entries: &[
                uniform(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let aboard_buffer = buffer(size_of::<Block>() as u64);
        let jobs_buffer = buffer(JOB_SIZE * SHADOWS as u64);
        let maps = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadows"),
            size: wgpu::Extent3d { width: SHADOW_SIZE, height: SHADOW_SIZE, depth_or_array_layers: SHADOWS as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_maps = (0..SHADOWS as u32)
            .map(|i| maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: i, array_layer_count: Some(1), ..Default::default() }))
            .collect();
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let aboard_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aboard"),
            layout: &aboard_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: aboard_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&compare) },
            ],
        });
        let jobs_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadows"),
            layout: &jobs_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: aboard_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &jobs_buffer, offset: 0, size: std::num::NonZeroU64::new(16) }) },
            ],
        });

        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, immediate_size: 0 })
        };
        let scene_pipes = layout(&[Some(&scene_layout), Some(&aboard_layout)]);
        let post_pipes = layout(&[Some(&post_layout)]);
        let shadow_pipes = layout(&[Some(&scene_layout), Some(&jobs_layout)]);
        let mesh_vertex = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32],
        };
        let ship_instance = wgpu::VertexBufferLayout {
            array_stride: size_of::<ShipInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4],
        };
        let glow_instance = wgpu::VertexBufferLayout {
            array_stride: size_of::<Glow>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
        };
        struct Look<'a> {
            vertex: &'a str,
            fragment: &'a str,
            buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
            format: wgpu::TextureFormat,
            blend: Option<wgpu::BlendState>,
            strip: bool,
            /// None outside the scene; otherwise whether depth is written.
            depth: Option<bool>,
        }
        let pipeline = |l: Look| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(l.fragment),
                layout: Some(if l.depth.is_some() { &scene_pipes } else { &post_pipes }),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(l.vertex), compilation_options: Default::default(), buffers: l.buffers },
                primitive: wgpu::PrimitiveState {
                    topology: if l.strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList },
                    ..Default::default()
                },
                depth_stencil: l.depth.map(|write| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: if l.depth.is_some() { SAMPLES } else { 1 }, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(l.fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: l.format, blend: l.blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let post = |fragment, format, blend| pipeline(Look { vertex: "full_vertex", fragment, buffers: &[], format, blend, strip: false, depth: None });
        let sky = pipeline(Look { vertex: "sky_vertex", fragment: "sky_fragment", buffers: &[], format: HDR, blend: None, strip: false, depth: Some(false) });
        let [ships, near_ships] = ["ship_fragment", "near_fragment"].map(|fragment| {
            pipeline(Look {
                vertex: "ship_vertex",
                fragment,
                buffers: &[Some(mesh_vertex.clone()), Some(ship_instance.clone())],
                format: HDR,
                blend: None,
                strip: false,
                depth: Some(true),
            })
        });
        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadows"),
            layout: Some(&shadow_pipes),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("shadow_vertex"), compilation_options: Default::default(), buffers: &[Some(mesh_vertex.clone()), Some(ship_instance.clone())] },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        let [shield_glow, holo] = [("shield_fragment", ADD), ("holo_fragment", OVER)].map(|(fragment, blend)| {
            pipeline(Look {
                vertex: "ship_vertex",
                fragment,
                buffers: &[Some(mesh_vertex.clone()), Some(ship_instance.clone())],
                format: HDR,
                blend: Some(blend),
                strip: false,
                depth: Some(false),
            })
        });
        let glow = pipeline(Look {
            vertex: "glow_vertex",
            fragment: "glow_fragment",
            buffers: &[Some(glow_instance)],
            format: HDR,
            blend: Some(ADD),
            strip: true,
            depth: Some(false),
        });
        let lens = post("lens", HDR, None);
        let overlay = post("overlay", HDR, Some(OVER));
        let first_down = post("first_down", HDR, None);
        let down = post("down", HDR, None);
        let up = post("up", HDR, Some(ADD));
        let finish = post("finish", format, None);

        let make_mesh = |v: Vec<Vertex>| Mesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count: v.len() as u32,
        };
        let fighter = make_mesh(mesh::fighter());
        let inside: Vec<Vec<Vertex>> = mesh::bridge::meshes().into_iter().chain(mesh::rooms::meshes()).collect();
        let ranges = std::array::from_fn(|i| mesh::rooms::ranges(&inside[mesh::bridge::MESHES + i]));
        let targets = Targets::new(&device, &post_layout, &sampler, [&effect_buffer, &holes_buffer], config.width, config.height);
        let egui = egui_wgpu::Renderer::new(&device, format, Default::default());
        Ok(Renderer {
            fighter_instances: Instances::new(&device),
            frigates: Model::ALL.map(|m| (make_mesh(big_ship(m).hull.clone()), Instances::new(&device))),
            shields: Model::ALL.map(|m| (make_mesh(mesh::Shield::new(m).mesh()), Instances::new(&device))),
            cockpit: mesh::cockpit::meshes().map(|m| (make_mesh(m), Instances::new(&device))),
            holos: std::array::from_fn(|_| Instances::new(&device)),
            panes: Display::ALL.map(|d| make_mesh(d.pane())),
            sheet_painter: egui_wgpu::Renderer::new(&device, SHEET_FORMAT, Default::default()),
            holo, systems, sheet,
            rings: (make_mesh(mesh::core_ring()), Instances::new(&device)),
            pieces: mesh::pieces::all().map(|m| (make_mesh(m), Instances::new(&device))),
            bridge: {
                let mut all = inside.into_iter();
                std::array::from_fn(|_| (make_mesh(all.next().unwrap_or_default()), Instances::new(&device)))
            },
            turrets: mesh::turrets().map(|m| (make_mesh(m), Instances::new(&device))),
            glow_instances: Instances::new(&device),
            keeper: Keeper::default(),
            shadows: true,
            aboard_buffer, aboard_group, jobs_buffer, jobs_group, shadow, shadow_maps, ranges,
            surface, device, queue, config, scenes, effect_buffer, holes_buffer, post_layout, sampler,
            sky, ships, near_ships, overlay, glow, shield_glow, lens, first_down, down, up, finish, targets, fighter, egui, card,
            #[cfg(feature = "film")]
            picture: Vec::new(),
        })
    }

    pub fn max_texture_side(&self) -> usize {
        self.device.limits().max_texture_dimension_2d as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == (self.config.width, self.config.height) {
            return;
        }
        (self.config.width, self.config.height) = (width, height);
        self.surface.configure(&self.device, &self.config);
        self.targets = Targets::new(&self.device, &self.post_layout, &self.sampler, [&self.effect_buffer, &self.holes_buffer], width, height);
    }

    /// Copies the picture back from the graphics card: rows of blue, green, red, alpha.
    #[cfg(feature = "film")]
    fn grab(&mut self, texture: &wgpu::Texture) {
        let (w, h) = (self.config.width, self.config.height);
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("picture lost"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("picture lost");
        self.picture.clear();
        let data = buffer.slice(..).get_mapped_range().expect("picture lost");
        for line in data.chunks(row as usize) {
            self.picture.extend_from_slice(&line[..(w * 4) as usize]);
        }
    }
    pub fn draw(&mut self, camera: &Camera, frame: &Frame, ui: Ui) {
        for (id, deltas) in &ui.textures.set {
            for delta in deltas {
                self.egui.update_texture(&self.device, &self.queue, *id, delta);
                self.sheet_painter.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        self.present(camera, frame, &ui);
        for id in &ui.textures.free {
            self.egui.free_texture(id);
            self.sheet_painter.free_texture(id);
        }
    }

    fn meshes(&self) -> impl Iterator<Item = (&Mesh, &Instances)> {
        let one = [(&self.fighter, &self.fighter_instances)];
        one.into_iter().chain(self.cockpit.iter().chain(&self.frigates).chain(&self.turrets).chain(&self.bridge).chain(&self.pieces).chain([&self.rings]).map(|(m, l)| (m, l)))
    }

    fn draw_ships(&self, pass: &mut wgpu::RenderPass, near: bool) {
        for (mesh, list) in self.meshes().filter(|(_, l)| !l.of(near).is_empty()) {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, list.buffer.slice(..));
            pass.draw(0..mesh.count, list.of(near));
        }
    }

    /// What is around a lamp, seen from there. Only its room is drawn: no light goes
    /// through the walls.
    fn draw_shadow(&self, encoder: &mut wgpu::CommandEncoder, model: Model, job: &Job) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shadow"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_maps[job.map],
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, &self.scenes[0].1, &[]);
        pass.set_bind_group(1, &self.jobs_group, &[(job.map as u64 * JOB_SIZE) as u32]);
        let rooms = mesh::bridge::MESHES + model as usize;
        for (i, (mesh, list)) in self.bridge.iter().enumerate().filter(|(_, m)| m.1.len > 0) {
            // The bridge itself and the rooms stand still, the others move.
            let corners = match i {
                0 => 0..mesh.count,
                i if i == rooms => self.ranges[model as usize].get(job.lamp.room).cloned().unwrap_or(0..0),
                i if i < mesh::bridge::MESHES + mesh::rooms::VEIL && job.alive => 0..mesh.count,
                _ => continue,
            };
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, list.buffer.slice(..));
            pass.draw(corners, 0..list.len);
        }
        if self.fighter_instances.len > 0 {
            pass.set_vertex_buffer(0, self.fighter.vertices.slice(..));
            pass.set_vertex_buffer(1, self.fighter_instances.buffer.slice(..));
            pass.draw(0..self.fighter.count, 0..self.fighter_instances.len);
        }
    }

    fn draw_holos(&self, pass: &mut wgpu::RenderPass) {
        pass.set_pipeline(&self.holo);
        let meshes = self.frigates.iter().map(|f| &f.0).chain([&self.fighter]).chain(&self.panes);
        for (mesh, list) in meshes.zip(&self.holos).filter(|(_, l)| l.len > 0) {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, list.buffer.slice(..));
            pass.draw(0..mesh.count, 0..list.len);
        }
    }

    fn draw_glows(&self, pass: &mut wgpu::RenderPass, near: bool) {
        let list = &self.glow_instances;
        if !list.of(near).is_empty() {
            pass.set_pipeline(&self.glow);
            pass.set_vertex_buffer(0, list.buffer.slice(..));
            pass.draw(0..4, list.of(near));
        }
    }

    fn present(&mut self, camera: &Camera, frame: &Frame, ui: &Ui) {
        use wgpu::CurrentSurfaceTexture as Got;
        let screen = match self.surface.get_current_texture() {
            Got::Success(t) => t,
            // The window changed: this frame is skipped and the next is right.
            Got::Suboptimal(_) | Got::Outdated | Got::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = screen.texture.create_view(&Default::default());
        let (w, h) = (self.config.width as f32, self.config.height as f32);

        let f = 1.0 / (camera.fov * 0.5).tan();
        let axis = |v: Vec3| { let a = camera.rot.rotate(v); [a.x, a.y, a.z, 0.0] };
        let s = sun();
        let fold = frame.fold;
        let mut scene: [[f32; 4]; 8] = [
            axis(vec3(1.0, 0.0, 0.0)),
            axis(vec3(0.0, 1.0, 0.0)),
            axis(Vec3::FORWARD),
            [f * h / w, f, NEAR, frame.seconds],
            [s.x, s.y, s.z, 0.0],
            [fold.to.x, fold.to.y, fold.to.z, fold.mouth],
            [fold.plane, fold.gone, fold.pace, 0.0],
            [0.0; 4],
        ];
        self.queue.write_buffer(&self.scenes[0].0, 0, bytemuck::cast_slice(&scene));
        scene[5][3] = 1.0;
        // The dashboard of a cockpit is at arm's length.
        scene[3][2] = 0.05;
        self.queue.write_buffer(&self.scenes[1].0, 0, bytemuck::cast_slice(&scene));
        self.queue.write_buffer(&self.holes_buffer, 0, bytemuck::cast_slice(&pack_holes(camera, frame, [f * h / w, f])));
        let gamma = if self.config.format.is_srgb() { 0.0f32 } else { 1.0 };
        self.queue.write_buffer(&self.effect_buffer, 0, bytemuck::cast_slice(&[frame.hurt, gamma, 0.0, 0.0]));
        let (d, q, world, near) = (&self.device, &self.queue, &frame.world, &frame.near);
        self.fighter_instances.fill(d, q, &world.fighters, &near.fighters);
        for (i, (_, list)) in self.frigates.iter_mut().enumerate() {
            list.fill(d, q, &world.frigates[i], &near.frigates[i]);
        }
        for ((_, list), items) in self.shields.iter_mut().zip(&frame.shields) {
            list.fill(d, q, items, &[]);
        }
        for (i, (_, list)) in self.cockpit.iter_mut().enumerate() {
            list.fill(d, q, &world.cockpit[i], &near.cockpit[i]);
        }
        for (list, items) in self.holos.iter_mut().zip(&frame.holos) {
            list.fill(d, q, items, &[]);
        }
        q.write_buffer(&self.systems, 0, bytemuck::cast_slice(&frame.systems));
        for (i, (_, list)) in self.turrets.iter_mut().enumerate() {
            list.fill(d, q, &world.turrets[i], &near.turrets[i]);
        }
        for (i, (_, list)) in self.bridge.iter_mut().enumerate() {
            list.fill(d, q, &world.bridge[i], &near.bridge[i]);
        }
        for (i, (_, list)) in self.pieces.iter_mut().enumerate() {
            list.fill(d, q, &world.pieces.0[i], &near.pieces.0[i]);
        }
        self.rings.1.fill(d, q, &world.rings, &near.rings);
        self.glow_instances.fill(d, q, &world.glows, &near.glows);

        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(aboard) = &frame.aboard {
            let (block, jobs) = self.keeper.follow(aboard, frame.seconds, self.shadows);
            self.queue.write_buffer(&self.aboard_buffer, 0, bytemuck::bytes_of(&*block));
            for job in &jobs {
                let Vec3 { x, y, z } = job.lamp.at;
                self.queue.write_buffer(&self.jobs_buffer, job.map as u64 * JOB_SIZE, bytemuck::cast_slice(&[x, y, z, job.lamp.room as f32]));
                self.draw_shadow(&mut encoder, aboard.model, job);
            }
        }
        let mut extra = Vec::new();
        if !ui.sheet.is_empty() {
            let size = egui_wgpu::ScreenDescriptor { size_in_pixels: SHEET.map(|v| v as u32), pixels_per_point: ui.pixels_per_point };
            extra = self.sheet_painter.update_buffers(&self.device, &self.queue, &mut encoder, &ui.sheet, &size);
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sheet"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.sheet,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.sheet_painter.render(&mut pass, &ui.sheet, &size);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.color,
                    depth_slice: None,
                    resolve_target: Some(&self.targets.resolved),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.scenes[0].1, &[]);
            pass.set_bind_group(1, &self.aboard_group, &[]);
            pass.set_pipeline(&self.ships);
            self.draw_ships(&mut pass, false);
            // After the ships, so that hidden sky costs nothing.
            pass.set_pipeline(&self.sky);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.shield_glow);
            for (mesh, list) in self.shields.iter().filter(|s| s.1.len > 0) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, list.buffer.slice(..));
                pass.draw(0..mesh.count, 0..list.len);
            }
            self.draw_glows(&mut pass, false);
        }
        let around = self.meshes().any(|(_, list)| !list.of(true).is_empty()) || !self.glow_instances.of(true).is_empty() || self.holos.iter().any(|l| l.len > 0);
        if around {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("near"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.color,
                    depth_slice: None,
                    resolve_target: Some(&self.targets.near),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.scenes[1].1, &[]);
            pass.set_bind_group(1, &self.aboard_group, &[]);
            pass.set_pipeline(&self.near_ships);
            self.draw_ships(&mut pass, true);
            self.draw_holos(&mut pass);
            self.draw_glows(&mut pass, true);
        }
        let mut fill = |label, target: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, input: &wgpu::BindGroup, keep: bool| {
            let load = if keep { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, input, &[]);
            pass.draw(0..3, 0..1);
        };
        let t = &self.targets;
        fill("lens", &t.bent, &self.lens, &t.lens, false);
        if around {
            fill("overlay", &t.bent, &self.overlay, &t.near_input, true);
        }
        for i in 0..BLOOM_LEVELS {
            fill("shrink", &t.bloom[i], if i == 0 { &self.first_down } else { &self.down }, &t.inputs[i], false);
        }
        for i in (1..BLOOM_LEVELS).rev() {
            fill("grow", &t.bloom[i - 1], &self.up, &t.inputs[i + 1], true);
        }
        fill("finish", &view, &self.finish, &t.finish, false);

        let size = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: ui.pixels_per_point };
        extra.extend(self.egui.update_buffers(&self.device, &self.queue, &mut encoder, &ui.shapes, &size));
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("interface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.egui.render(&mut pass, &ui.shapes, &size);
        }
        self.queue.submit(extra.into_iter().chain([encoder.finish()]));
        #[cfg(feature = "film")]
        self.grab(&screen.texture);
        self.queue.present(screen);
    }
}

/// The black holes that look largest, nearest first, in the camera's axes.
fn pack_holes(camera: &Camera, frame: &Frame, lens: [f32; 2]) -> Vec<[f32; 4]> {
    let view = |v: Vec3| camera.rot.conjugate().rotate(v);
    let mut list: Vec<&Hole> = frame.holes.iter().filter(|h| h.radius > 0.0 && view(h.at).z > -h.reach).collect();
    list.sort_by(|a, b| (b.radius / b.at.length()).total_cmp(&(a.radius / a.at.length())));
    let mut bubbles: Vec<&Bubble> = frame.bubbles.iter().filter(|b| b.radius > 0.0 && view(b.at).z > -b.radius).collect();
    bubbles.sort_by(|a, b| (b.radius / b.at.length()).total_cmp(&(a.radius / a.at.length())));
    bubbles.truncate(HOLES / 3);
    list.truncate(HOLES - bubbles.len());
    list.sort_by(|a, b| a.at.length().total_cmp(&b.at.length()));
    let four = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
    let mut out = vec![[lens[0], lens[1], frame.seconds, (bubbles.len() + list.len()) as f32]];
    // `lens` tells these from holes by their third number.
    for b in bubbles {
        let kind = if b.ripple { -2.0 } else { -1.0 };
        out.extend([four(view(b.at), b.radius), [0.0, 0.0, 0.0, kind], [0.0, 0.0, 0.0, b.pinch], [b.color[0], b.color[1], b.color[2], b.glow]]);
    }
    for h in list {
        out.extend([four(view(h.at), h.radius), four(view(h.axis), h.disc), four(view(h.side), h.reach), [h.color[0], h.color[1], h.color[2], h.ring]]);
    }
    out
}

impl Targets {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, sampler: &wgpu::Sampler, [effect, holes]: [&wgpu::Buffer; 2], w: u32, h: u32) -> Targets {
        let texture = |w: u32, h: u32, format, samples| {
            let sampled = if samples == 1 { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() };
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | sampled,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let (resolved, bent, near) = (texture(w, h, HDR, 1), texture(w, h, HDR, 1), texture(w, h, HDR, 1));
        let bloom: Vec<_> = (1..=BLOOM_LEVELS as u32).map(|i| texture(w >> i, h >> i, HDR, 1)).collect();
        let unused = texture(1, 1, HDR, 1);
        let group = |image: &wgpu::TextureView, second: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(image) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(second) },
                    wgpu::BindGroupEntry { binding: 3, resource: effect.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: holes.as_entire_binding() },
                ],
            })
        };
        let inputs = std::iter::once(&bent).chain(&bloom).map(|v| group(v, &unused)).collect();
        Targets { color: texture(w, h, HDR, SAMPLES), depth: texture(w, h, DEPTH, SAMPLES), finish: group(&bent, &bloom[0]), lens: group(&resolved, &unused), near_input: group(&near, &unused), near, resolved, bent, bloom, inputs }
    }
}
