//! Draws a frame with the graphics card: sky, ships, glows, then the glow
//! around bright parts, and the interface on top.

use std::sync::Arc;

use battle_core::math::{Quat, Vec3, vec3};
use battle_core::sim::Team;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::mesh::frigates::frigate;
use crate::mesh::{self, Vertex};

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const BLOOM_LEVELS: usize = 5;
const NEAR: f32 = 0.5;
/// Also in `Holes`.
const HOLES: usize = 24;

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
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ShipInstance {
    pub place: [f32; 4],
    pub rot: [f32; 4],
    pub tint: [f32; 4],
    pub state: [f32; 4],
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

/// Everything to draw. Positions are relative to the camera.
#[derive(Default)]
pub struct Frame {
    pub fighters: Vec<ShipInstance>,
    /// Of each team.
    pub frigates: [Vec<ShipInstance>; 2],
    /// The inside of the player's ship, around the camera.
    pub cockpits: Vec<ShipInstance>,
    /// The bridge of a frigate around the camera and its crew, in the order of
    /// `mesh::bridge::meshes`.
    pub bridge: [Vec<ShipInstance>; 7],
    /// Parts of turrets, in the order of `mesh::turrets`.
    pub turrets: [Vec<ShipInstance>; 4],
    /// Around the black holes of frigates, see `mesh::core_ring`.
    pub rings: Vec<ShipInstance>,
    /// The shield of a frigate where something hits it: `tint` is its colour
    /// and how fresh the hit is, `state` where it is and how far it spreads.
    pub shields: [Vec<ShipInstance>; 2],
    pub glows: Vec<Glow>,
    pub holes: Vec<Hole>,
    pub bubbles: Vec<Bubble>,
    /// Where the player rushes, and at what share of the speed of light the sky
    /// should look.
    pub rush: (Vec3, f32),
    /// 0 to 1: how red the edges of the screen are.
    pub hurt: f32,
    pub seconds: f32,
}

pub struct Ui {
    pub shapes: Vec<egui::ClippedPrimitive>,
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
    len: u32,
}

impl Instances {
    fn new(device: &wgpu::Device) -> Instances {
        Instances { buffer: Self::allocate(device, 4096), len: 0 }
    }
    fn allocate(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    fn fill<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(items);
        if bytes.len() as u64 > self.buffer.size() {
            self.buffer = Self::allocate(device, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        self.len = items.len() as u32;
    }
}

/// Images whose size follows the window's.
struct Targets {
    color: wgpu::TextureView,
    resolved: wgpu::TextureView,
    /// The scene once black holes have bent its light.
    bent: wgpu::TextureView,
    lens: wgpu::BindGroup,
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
    scene_buffer: wgpu::Buffer,
    scene_group: wgpu::BindGroup,
    effect_buffer: wgpu::Buffer,
    holes_buffer: wgpu::Buffer,
    post_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sky: wgpu::RenderPipeline,
    ships: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
    shield_glow: wgpu::RenderPipeline,
    lens: wgpu::RenderPipeline,
    first_down: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    targets: Targets,
    fighter: Mesh,
    cockpit: Mesh,
    fighter_instances: Instances,
    /// Of each team, with their shields after them.
    frigates: [(Mesh, Instances); 2],
    shields: [(Mesh, Instances); 2],
    cockpit_instances: Instances,
    bridge: [(Mesh, Instances); 7],
    turrets: [(Mesh, Instances); 4],
    rings: (Mesh, Instances),
    glow_instances: Instances,
    egui: egui_wgpu::Renderer,
    pub card: String,
}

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
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("scene"), entries: &[uniform(0)] });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                picture(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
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
        let scene_buffer = buffer(96);
        let effect_buffer = buffer(16);
        let holes_buffer = buffer(16 + 64 * HOLES as u64);
        let scene_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout: &scene_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: scene_buffer.as_entire_binding() }],
        });

        let layout = |group: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(group)], immediate_size: 0 })
        };
        let (scene_pipes, post_pipes) = (layout(&scene_layout), layout(&post_layout));
        let mesh_vertex = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32],
        };
        let ship_instance = wgpu::VertexBufferLayout {
            array_stride: size_of::<ShipInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4],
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
        let ships = pipeline(Look {
            vertex: "ship_vertex",
            fragment: "ship_fragment",
            buffers: &[Some(mesh_vertex.clone()), Some(ship_instance.clone())],
            format: HDR,
            blend: None,
            strip: false,
            depth: Some(true),
        });
        let shield_glow = pipeline(Look {
            vertex: "ship_vertex",
            fragment: "shield_fragment",
            buffers: &[Some(mesh_vertex), Some(ship_instance)],
            format: HDR,
            blend: Some(ADD),
            strip: false,
            depth: Some(false),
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
        let first_down = post("first_down", HDR, None);
        let down = post("down", HDR, None);
        let up = post("up", HDR, Some(ADD));
        let finish = post("finish", format, None);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let make_mesh = |v: Vec<Vertex>| Mesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count: v.len() as u32,
        };
        let (fighter, cockpit) = (make_mesh(mesh::fighter()), make_mesh(mesh::cockpit()));
        const TEAMS: [Team; 2] = [Team::Blue, Team::Red];
        let targets = Targets::new(&device, &post_layout, &sampler, [&effect_buffer, &holes_buffer], config.width, config.height);
        let egui = egui_wgpu::Renderer::new(&device, format, Default::default());
        Ok(Renderer {
            fighter_instances: Instances::new(&device),
            frigates: TEAMS.map(|t| (make_mesh(frigate(t).hull.clone()), Instances::new(&device))),
            shields: TEAMS.map(|t| (make_mesh(mesh::Shield::new(t).mesh()), Instances::new(&device))),
            cockpit_instances: Instances::new(&device),
            rings: (make_mesh(mesh::core_ring()), Instances::new(&device)),
            bridge: mesh::bridge::meshes().map(|m| (make_mesh(m), Instances::new(&device))),
            turrets: mesh::turrets().map(|m| (make_mesh(m), Instances::new(&device))),
            glow_instances: Instances::new(&device),
            surface, device, queue, config, scene_buffer, scene_group, effect_buffer, holes_buffer, post_layout, sampler,
            sky, ships, glow, shield_glow, lens, first_down, down, up, finish, targets, fighter, cockpit, egui, card,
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

    pub fn draw(&mut self, camera: &Camera, frame: &Frame, ui: Ui) {
        for (id, deltas) in &ui.textures.set {
            for delta in deltas {
                self.egui.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        self.present(camera, frame, &ui);
        for id in &ui.textures.free {
            self.egui.free_texture(id);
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
        let scene: [[f32; 4]; 6] = [
            axis(vec3(1.0, 0.0, 0.0)),
            axis(vec3(0.0, 1.0, 0.0)),
            axis(Vec3::FORWARD),
            [f * h / w, f, NEAR, frame.seconds],
            [s.x, s.y, s.z, 0.0],
            [frame.rush.0.x, frame.rush.0.y, frame.rush.0.z, frame.rush.1],
        ];
        self.queue.write_buffer(&self.scene_buffer, 0, bytemuck::cast_slice(&scene));
        self.queue.write_buffer(&self.holes_buffer, 0, bytemuck::cast_slice(&pack_holes(camera, frame, [f * h / w, f])));
        let gamma = if self.config.format.is_srgb() { 0.0f32 } else { 1.0 };
        self.queue.write_buffer(&self.effect_buffer, 0, bytemuck::cast_slice(&[frame.hurt, gamma, 0.0, 0.0]));
        self.fighter_instances.fill(&self.device, &self.queue, &frame.fighters);
        for ((_, list), items) in self.frigates.iter_mut().zip(&frame.frigates).chain(self.shields.iter_mut().zip(&frame.shields)) {
            list.fill(&self.device, &self.queue, items);
        }
        self.cockpit_instances.fill(&self.device, &self.queue, &frame.cockpits);
        for ((_, list), items) in self.turrets.iter_mut().zip(&frame.turrets).chain(self.bridge.iter_mut().zip(&frame.bridge)) {
            list.fill(&self.device, &self.queue, items);
        }
        self.rings.1.fill(&self.device, &self.queue, &frame.rings);
        self.glow_instances.fill(&self.device, &self.queue, &frame.glows);

        let mut encoder = self.device.create_command_encoder(&Default::default());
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
            pass.set_bind_group(0, &self.scene_group, &[]);
            pass.set_pipeline(&self.ships);
            let ships = [(&self.fighter, &self.fighter_instances), (&self.cockpit, &self.cockpit_instances)];
            for (mesh, list) in ships.into_iter().chain(self.frigates.iter().chain(&self.turrets).chain(&self.bridge).chain([&self.rings]).map(|(m, l)| (m, l))) {
                if list.len > 0 {
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_vertex_buffer(1, list.buffer.slice(..));
                    pass.draw(0..mesh.count, 0..list.len);
                }
            }
            // After the ships, so that hidden sky costs nothing.
            pass.set_pipeline(&self.sky);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.shield_glow);
            for (mesh, list) in self.shields.iter().filter(|s| s.1.len > 0) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, list.buffer.slice(..));
                pass.draw(0..mesh.count, 0..list.len);
            }
            if self.glow_instances.len > 0 {
                pass.set_pipeline(&self.glow);
                pass.set_vertex_buffer(0, self.glow_instances.buffer.slice(..));
                pass.draw(0..4, 0..self.glow_instances.len);
            }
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
        for i in 0..BLOOM_LEVELS {
            fill("shrink", &t.bloom[i], if i == 0 { &self.first_down } else { &self.down }, &t.inputs[i], false);
        }
        for i in (1..BLOOM_LEVELS).rev() {
            fill("grow", &t.bloom[i - 1], &self.up, &t.inputs[i + 1], true);
        }
        fill("finish", &view, &self.finish, &t.finish, false);

        let size = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: ui.pixels_per_point };
        let extra = self.egui.update_buffers(&self.device, &self.queue, &mut encoder, &ui.shapes, &size);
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
        let (resolved, bent) = (texture(w, h, HDR, 1), texture(w, h, HDR, 1));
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
        Targets { color: texture(w, h, HDR, SAMPLES), depth: texture(w, h, DEPTH, SAMPLES), finish: group(&bent, &bloom[0]), lens: group(&resolved, &unused), resolved, bent, bloom, inputs }
    }
}
