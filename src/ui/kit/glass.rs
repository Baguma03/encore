//! The glass that the panels are made of: the display behind them, small and blurred. The shapes
//! that the layout has drawn in this frame are drawn once more with the app's own renderer, into a
//! texture of a few hundred pixels, which two passes blur so far that no text or shape can be made
//! out. The display's own text is left out. [`super::Material::base`] paints the part that lies
//! behind a panel, below a tint that is almost opaque.

use egui::epaint::ClippedShape;
use egui::layers::PaintList;
use egui::{Context, LayerId, Pos2, Rect, Shape, TextureId, Vec2};
use egui_wgpu::{RenderState, ScreenDescriptor};
use wgpu::util::DeviceExt;

use super::super::panel_theme::PanelTheme;

/// Height of the blurred texture in a wide window, and its width in a tall one.
const SHORT_SIDE: f32 = 68.0;
/// How many times larger the texture is that the display is drawn into.
const SCENE: u32 = 2;
/// Seconds between two pictures of a display that keeps changing: under the tint nobody sees more.
const PERIOD: f64 = 0.1;
/// Seconds that the textures stay after the last panel is gone.
const KEEP: f64 = 4.0;

/// The size of the textures of the glass, and the part of the display that they show.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    /// Of the blurred texture; the display is drawn [`SCENE`] times as large.
    size: [u32; 2],
    /// Pixels of the drawn display to a point.
    pixels_per_point: f32,
    over: Rect,
}

impl Plan {
    /// For a window of `points` and this many pixels to a point.
    fn new(points: Vec2, pixels_per_point: f32) -> Option<Self> {
        let pixels = points * pixels_per_point;
        let cell = (pixels.min_elem() / SHORT_SIDE).max(1.0);
        // Rounded down, so that the texture has no empty edge.
        let size = [pixels.x, pixels.y].map(|side| (side / cell).floor() as u32);
        let scale = pixels_per_point * SCENE as f32 / cell;
        let shown = Vec2::new(size[0] as f32, size[1] as f32) * SCENE as f32 / scale;
        size.iter().all(|&side| side > 0).then_some(Self {
            size,
            pixels_per_point: scale,
            over: Rect::from_min_size(Pos2::ZERO, shown),
        })
    }
}

/// The texture of the glass and the part of the display, in points, that it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub texture: TextureId,
    pub over: Rect,
}

impl Pane {
    /// The part of the texture that lies behind `rect`.
    pub fn behind(&self, rect: Rect) -> Rect {
        let at = |pos: Pos2| ((pos - self.over.min) / self.over.size()).to_pos2();
        Rect::from_min_max(at(rect.min), at(rect.max))
    }
}

/// What the glass shows: which shapes, where, and between which tones.
#[derive(Clone, Debug, PartialEq)]
struct Picture {
    shapes: Vec<ClippedShape>,
    plan: Plan,
    tones: [f32; 2],
}

/// Decides when a new picture is due.
#[derive(Debug, Default)]
struct Watch {
    picture: Option<Picture>,
    made: f64,
    /// It was drawn again after the frame that brought it. In that frame its new glyphs and images
    /// are not on the graphics card yet.
    settled: bool,
    /// When a panel last showed.
    used: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Nothing,
    Draw,
    /// Let the textures go.
    Free,
}

impl Watch {
    /// What to do at the time `now`, with panels made of glass `shown` or not, over the display that
    /// `picture` returns.
    fn next(&mut self, now: f64, shown: bool, picture: impl FnOnce() -> Picture) -> Work {
        if !shown {
            let over = self.picture.is_some() && now - self.used >= KEEP;
            if over {
                *self = Self::default();
                return Work::Free;
            }
            return Work::Nothing;
        }
        self.used = now;
        let soon = (0.0..PERIOD).contains(&(now - self.made));
        if self.picture.is_some() && self.settled && soon {
            return Work::Nothing;
        }
        let picture = picture();
        if self.picture.as_ref() == Some(&picture) {
            let again = !self.settled;
            self.settled = true;
            return if again { Work::Draw } else { Work::Nothing };
        }
        if self.picture.is_some() && soon {
            return Work::Nothing;
        }
        self.picture = Some(picture);
        self.made = now;
        self.settled = false;
        Work::Draw
    }
}

/// Whether the glass has this shape of the display in it. It has no text, which would be blurred to
/// smears that move with the lyrics.
fn shows(shape: &Shape) -> bool {
    !matches!(shape, Shape::Text(_) | Shape::Noop)
}

/// The glass of all panels.
#[derive(Default)]
pub struct Glass {
    watch: Watch,
    gpu: Option<Gpu>,
    pane: Option<Pane>,
}

impl Glass {
    /// Follows the display, whose layout has been drawn in this frame, while panels of the theme `t`
    /// are `shown` over it. `gpu` is what the app draws with; without it there is no glass. Asks for
    /// no frame.
    pub fn follow(
        &mut self,
        ctx: &Context,
        gpu: Option<&RenderState>,
        t: &PanelTheme,
        shown: bool,
    ) {
        // Another format would take the colours for linear ones.
        let gpu = gpu.filter(|gpu| !gpu.target_format.is_srgb());
        let plan = Plan::new(ctx.content_rect().size(), ctx.pixels_per_point());
        let (Some(state), Some(plan)) = (gpu, plan) else {
            return;
        };
        if shown && self.gpu.is_none() {
            // The first panel of all begins to fade in and shows nothing yet. Its glass is made in the
            // next frame, so that neither has all of the work.
            self.gpu = Some(Gpu::new(&state.device));
            return;
        }
        let picture = || Picture {
            shapes: ctx.graphics(|graphics| {
                let display = graphics.get(LayerId::background());
                let shapes = display.into_iter().flat_map(PaintList::all_entries);
                shapes
                    .filter(|shape| shows(&shape.shape))
                    .cloned()
                    .collect()
            }),
            plan,
            tones: t.tones(),
        };
        match self.watch.next(ctx.input(|i| i.time), shown, picture) {
            Work::Nothing => {}
            Work::Draw => {
                if let (Some(gpu), Some(picture)) = (&mut self.gpu, &self.watch.picture) {
                    self.pane = Some(gpu.draw(ctx, state, picture));
                }
            }
            Work::Free => {
                self.pane = None;
                if let Some(gpu) = &mut self.gpu {
                    gpu.free(state);
                }
            }
        }
    }

    /// The glass to paint, if there is any.
    pub fn pane(&self) -> Option<Pane> {
        self.pane
    }
}

const SHADER: &str = "
struct Pass { step: vec2<f32>, tones: vec2<f32> }

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;
@group(0) @binding(2) var<uniform> pass_: Pass;

struct Corner { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex fn whole(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4<f32>(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y, 0.0, 1.0), uv);
}

fn read(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(source, linear, uv, 0.0).rgb;
}

// The mean of four by four texels, with its tone between the two of `tones` and its hue kept.
@fragment fn shrink(in: Corner) -> @location(0) vec4<f32> {
    let d = pass_.step;
    var c = read(in.uv + d) + read(in.uv - d);
    c += read(in.uv + vec2<f32>(d.x, -d.y)) + read(in.uv + vec2<f32>(-d.x, d.y));
    c *= 0.25;
    let most = max(c.r, max(c.g, c.b));
    c /= 1.0 + most * (1.0 / pass_.tones.y - 1.0);
    return vec4<f32>(pass_.tones.x + (1.0 - pass_.tones.x) * c, 1.0);
}

@fragment fn blur(in: Corner) -> @location(0) vec4<f32> {
    var sum = vec3<f32>(0.0);
    var weights = 0.0;
    for (var i = -7; i <= 7; i++) {
        let x = f32(i);
        let weight = exp(-x * x / 18.0);
        sum += weight * read(in.uv + x * pass_.step);
        weights += weight;
    }
    return vec4<f32>(sum / weights, 1.0);
}
";

/// Format of the blurred textures; the first one has that of the app's own window.
const BLURRED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What draws the glass, made when it is first needed.
struct Gpu {
    shrink: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    textures: Option<Textures>,
}

/// The textures for a window of one size.
struct Textures {
    plan: Plan,
    scene: wgpu::TextureView,
    blurred: [wgpu::TextureView; 2],
    /// The step and the tones of the first pass.
    pass: wgpu::Buffer,
    /// What each pass reads.
    sources: [wgpu::BindGroup; 3],
    id: TextureId,
}

impl Gpu {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("glass"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("whole"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    targets: &[Some(BLURRED.into())],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            shrink: pipeline("shrink"),
            blur: pipeline("blur"),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            textures: None,
        }
    }

    fn textures(&self, state: &RenderState, plan: Plan) -> Textures {
        let device = &state.device;
        let [w, h] = plan.size;
        let view = |scale, format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("glass"),
                size: wgpu::Extent3d {
                    width: scale * w,
                    height: scale * h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let scene = view(SCENE, state.target_format);
        let blurred = [view(1, BLURRED), view(1, BLURRED)];
        let buffer = |step: [f32; 2]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("glass"),
                contents: &pass_bytes(step, [0.0, 1.0]),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let source = |pipeline: &wgpu::RenderPipeline, view, pass: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glass"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: pass.as_entire_binding(),
                    },
                ],
            })
        };
        let pass = buffer(scene_step(plan));
        let sources = [
            source(&self.shrink, &scene, &pass),
            source(&self.blur, &blurred[0], &buffer([1.0 / w as f32, 0.0])),
            source(&self.blur, &blurred[1], &buffer([0.0, 1.0 / h as f32])),
        ];
        let linear = wgpu::FilterMode::Linear;
        let mut renderer = state.renderer.write();
        let id = match &self.textures {
            Some(before) => {
                let id = before.id;
                renderer.update_egui_texture_from_wgpu_texture(device, &blurred[0], linear, id);
                id
            }
            None => renderer.register_native_texture(device, &blurred[0], linear),
        };
        Textures {
            plan,
            scene,
            blurred,
            pass,
            sources,
            id,
        }
    }

    /// Draws `picture` and blurs it.
    fn draw(&mut self, ctx: &Context, state: &RenderState, picture: &Picture) -> Pane {
        let Picture { plan, tones, .. } = *picture;
        let textures = match self.textures.take_if(|textures| textures.plan == plan) {
            Some(textures) => textures,
            None => self.textures(state, plan),
        };
        let primitives = ctx.tessellate(picture.shapes.clone(), ctx.pixels_per_point());
        let screen = ScreenDescriptor {
            size_in_pixels: plan.size.map(|side| SCENE * side),
            pixels_per_point: plan.pixels_per_point,
        };
        let RenderState { device, queue, .. } = state;
        queue.write_buffer(&textures.pass, 0, &pass_bytes(scene_step(plan), tones));
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands;
        {
            let mut renderer = state.renderer.write();
            commands = renderer.update_buffers(device, queue, &mut encoder, &primitives, &screen);
            let mut pass = begin(&mut encoder, &textures.scene).forget_lifetime();
            renderer.render(&mut pass, &primitives, &screen);
        }
        let [first, second] = &textures.blurred;
        let passes = [
            (&self.shrink, first),
            (&self.blur, second),
            (&self.blur, first),
        ];
        for ((pipeline, target), source) in passes.into_iter().zip(&textures.sources) {
            let mut pass = begin(&mut encoder, target);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, source, &[]);
            pass.draw(0..3, 0..1);
        }
        commands.push(encoder.finish());
        queue.submit(commands);
        let texture = textures.id;
        self.textures = Some(textures);
        Pane {
            texture,
            over: plan.over,
        }
    }

    fn free(&mut self, state: &RenderState) {
        if let Some(textures) = self.textures.take() {
            state.renderer.write().free_texture(&textures.id);
        }
    }
}

/// From the middle of a texel of the blurred texture to those of the display around it.
fn scene_step(plan: Plan) -> [f32; 2] {
    plan.size.map(|side| 0.25 / side as f32)
}

fn pass_bytes(step: [f32; 2], tones: [f32; 2]) -> Vec<u8> {
    let values = step.into_iter().chain(tones);
    values.flat_map(f32::to_ne_bytes).collect()
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("glass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use egui::{Color32, RawInput};

    use super::*;

    fn picture(right: f32) -> Picture {
        let clip_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let shape = Shape::rect_filled(clip_rect.with_max_x(right), 0.0, Color32::RED);
        Picture {
            shapes: vec![ClippedShape {
                clip_rect,
                shape,
                transform_after_tessellation: Default::default(),
            }],
            plan: Plan::new(clip_rect.size(), 1.0).expect("a plan"),
            tones: [0.0, 1.0],
        }
    }

    /// 30 frames a second for `seconds` from `start` on, and how many pictures they make.
    fn drawn(
        watch: &mut Watch,
        start: f64,
        seconds: f64,
        shown: bool,
        right: impl Fn(f64) -> f32,
    ) -> usize {
        let frames = (0..(30.0 * seconds) as u32).map(|i| start + f64::from(i) / 30.0);
        let work = frames.filter(|&now| {
            let picture = || {
                assert!(shown, "nobody looks at the display while no panel shows");
                picture(right(now))
            };
            watch.next(now, shown, picture) == Work::Draw
        });
        work.count()
    }

    #[test]
    fn nothing_is_drawn_while_no_panel_shows() {
        let mut watch = Watch::default();
        assert_eq!(drawn(&mut watch, 0.0, 10.0, false, |now| now as f32), 0);
        assert!(watch.picture.is_none());
    }

    #[test]
    fn a_display_that_stays_the_same_is_drawn_twice() {
        // Once at once and once when all that the frame brought is there.
        let mut watch = Watch::default();
        assert_eq!(watch.next(5.0, true, || picture(1.0)), Work::Draw);
        assert_eq!(watch.next(5.03, true, || picture(1.0)), Work::Draw);
        assert_eq!(drawn(&mut watch, 5.06, 60.0, true, |_| 1.0), 0);
        // Whatever it is that changes.
        let mut now = 70.0;
        let other = |change: fn(&mut Picture)| {
            let mut picture = picture(1.0);
            change(&mut picture);
            picture
        };
        for change in [
            (|p| p.tones = [0.5, 1.0]) as fn(&mut Picture),
            |p| p.plan.over = p.plan.over.expand(1.0),
            |p| p.shapes.clear(),
        ] {
            assert_eq!(watch.next(now, true, || other(change)), Work::Draw);
            assert_eq!(watch.next(now + 0.01, true, || other(change)), Work::Draw);
            assert_eq!(watch.next(now + 1.0, true, || other(change)), Work::Nothing);
            now += 2.0;
        }
    }

    #[test]
    fn a_display_that_moves_is_drawn_ten_times_a_second() {
        let mut watch = Watch::default();
        let count = drawn(&mut watch, 0.0, 10.0, true, |now| 100.0 * now as f32);
        assert!((70..=101).contains(&count), "{count}");
        // What it comes to rest on is drawn too.
        let last = picture(7.0);
        assert!(drawn(&mut watch, 10.0, 1.0, true, |_| 7.0) >= 1);
        assert_eq!(watch.picture, Some(last));
    }

    #[test]
    fn the_textures_go_some_seconds_after_the_last_panel() {
        let mut watch = Watch::default();
        let never = || unreachable!("no panel shows");
        assert_eq!(drawn(&mut watch, 0.0, 1.0, true, |_| 1.0), 2);
        assert_eq!(watch.next(2.0, false, never), Work::Nothing);
        // Back in time, nothing has to be made anew.
        assert_eq!(watch.next(3.0, true, || picture(1.0)), Work::Nothing);
        assert_eq!(watch.next(6.9, false, never), Work::Nothing);
        assert_eq!(watch.next(7.1, false, never), Work::Free);
        assert_eq!(watch.next(8.0, false, never), Work::Nothing);
        assert_eq!(watch.next(9.0, true, || picture(1.0)), Work::Draw);
    }

    #[test]
    fn the_texture_is_small_and_covers_the_window() {
        for size in [
            [640.0, 480.0],
            [909.0, 998.0],
            [1920.0, 1080.0],
            [3840.0, 2160.0],
        ] {
            for pixels_per_point in [1.0, 1.25, 2.0] {
                let points = Vec2::from(size) / pixels_per_point;
                let plan = Plan::new(points, pixels_per_point).expect("a plan");
                let [w, h] = plan.size.map(|side| (SCENE * side) as f32);
                assert!(w.min(h) <= 136.0, "{size:?} {w} {h}");
                // What is missing at the right and at the bottom is less than the blur blends.
                let missing = points - plan.over.size();
                assert!(missing.min_elem() >= -0.01, "{size:?} {missing}");
                assert!(
                    missing.max_elem() < 0.02 * points.max_elem(),
                    "{size:?} {missing}"
                );
                let shown = Vec2::new(w, h) / plan.pixels_per_point;
                assert!((shown - plan.over.size()).length() < 0.01);
            }
        }
        assert_eq!(Plan::new(Vec2::ZERO, 1.0), None);
    }

    #[test]
    fn there_is_no_glass_without_a_graphics_card() {
        let ctx = Context::default();
        let mut glass = Glass::default();
        for _ in 0..3 {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                glass.follow(ui.ctx(), None, &PanelTheme::default(), true);
            });
            output.textures_delta.clear();
            assert_eq!(glass.pane(), None);
        }
    }

    #[test]
    fn the_glass_has_no_text() {
        let ctx = Context::default();
        let mut shown = vec![];
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.painter()
                .rect_filled(Rect::EVERYTHING, 0.0, Color32::RED);
            ui.label("Lanterns");
        });
        output.textures_delta.clear();
        shown.extend(output.shapes.iter().map(|shape| shows(&shape.shape)));
        assert_eq!(shown.iter().filter(|shown| **shown).count(), 1, "{shown:?}");
        assert!(shown.len() > 1);
    }

    /// Draws glass over a display that is white on the left and black on the right, lets it go, makes
    /// it again and changes the size of the window.
    #[test]
    #[ignore = "needs a GPU"]
    fn glass_comes_and_goes() {
        let screen = headless::Screen::new([960, 540]);
        let gpu = screen.state();
        let mut glass = Glass::default();
        let t = PanelTheme::default();
        let mut frame = |now: f64, shown: bool| {
            screen.frame(now, |ui| {
                let whole = ui.max_rect();
                ui.painter().rect_filled(whole, 0.0, Color32::BLACK);
                let left = whole.with_max_x(whole.center().x);
                ui.painter().rect_filled(left, 0.0, Color32::WHITE);
                glass.follow(ui.ctx(), Some(&gpu), &t, shown);
                if let Some(pane) = glass.pane() {
                    ui.painter()
                        .image(pane.texture, whole, pane.behind(whole), Color32::WHITE);
                }
            });
            screen.wait();
            glass.pane().is_some()
        };
        assert!(!frame(0.0, false));
        // The first frame prepares for it.
        assert!(!frame(1.0, true));
        for now in [1.1, 1.2, 1.3] {
            assert!(frame(now, true));
        }
        let picture = screen.picture();
        let grey = |x| picture.get_pixel(x, 270).0[0];
        let [darkest, lightest] = t.tones().map(|tone| (255.0 * tone).round());
        assert!(
            f32::from(grey(5)) - lightest <= 1.0 && grey(5) > 140,
            "{}",
            grey(5)
        );
        assert!(f32::from(grey(955)) - darkest <= 1.0, "{}", grey(955));
        let steepest = (1..960).map(|x| grey(x - 1).abs_diff(grey(x))).max();
        assert!(steepest <= Some(4), "{steepest:?}");

        assert!(frame(2.0, false));
        assert!(!frame(6.0, false));
        assert!(frame(7.0, true));
        screen.ctx().set_zoom_factor(1.5);
        for now in [8.0, 8.1, 8.2] {
            assert!(frame(now, true));
        }
    }
}

/// Encore's window without a screen, for pictures of panels with their glass.
#[cfg(test)]
pub mod headless {
    use std::sync::mpsc;

    use egui::{RawInput, Ui};
    use egui_wgpu::{RendererOptions, WgpuSetup};

    use super::*;
    use crate::{atlas, gpu};

    /// Draws frames in the same order as eframe: first what `draw` does with the graphics card,
    /// then the textures that the frame brings, then its shapes.
    pub struct Screen {
        state: RenderState,
        ctx: Context,
        size: [u32; 2],
        target: wgpu::Texture,
    }

    impl Screen {
        pub fn new(size: [u32; 2]) -> Self {
            let attempt = gpu::attempts()[0];
            let config = gpu::window_configuration(attempt);
            let WgpuSetup::CreateNew(setup) = &config.wgpu_setup else {
                unreachable!("Encore makes its own device")
            };
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
            descriptor.backends = setup.instance_descriptor.backends;
            let instance = wgpu::Instance::new(descriptor);
            let options = RendererOptions::default();
            let state = RenderState::create(&config, &instance, None, options);
            let state = pollster::block_on(state).expect("a graphics card");
            let target = state.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("screen"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: state.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let ctx = Context::default();
            crate::ui::install_fonts(&ctx);
            Self {
                state,
                ctx,
                size,
                target,
            }
        }

        pub fn ctx(&self) -> &Context {
            &self.ctx
        }

        /// What eframe gives the app.
        pub fn state(&self) -> RenderState {
            self.state.clone()
        }

        /// One frame at `time`.
        pub fn frame(&self, time: f64, mut draw: impl FnMut(&mut Ui)) {
            let [w, h] = self.size;
            let RenderState { device, queue, .. } = &self.state;
            let most = device.limits().max_texture_dimension_2d as usize;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(w as f32, h as f32),
                )),
                max_texture_side: Some(atlas::side(w.min(h) as f32, 1.0, most)),
                time: Some(time),
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, &mut draw);
            });
            let mut textures = std::mem::take(&mut output.textures_delta);
            let screen = ScreenDescriptor {
                size_in_pixels: self.size,
                pixels_per_point: output.pixels_per_point,
            };
            let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
            let mut renderer = self.state.renderer.write();
            for (id, deltas) in textures.set.drain() {
                for delta in &deltas {
                    renderer.update_texture(device, queue, id, delta);
                }
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut commands =
                renderer.update_buffers(device, queue, &mut encoder, &primitives, &screen);
            {
                let view = self.target.create_view(&Default::default());
                let mut pass = begin(&mut encoder, &view).forget_lifetime();
                renderer.render(&mut pass, &primitives, &screen);
            }
            commands.push(encoder.finish());
            queue.submit(commands);
            for id in textures.free.drain() {
                renderer.free_texture(&id);
            }
        }

        /// The last frame.
        pub fn picture(&self) -> image::RgbaImage {
            let [w, h] = self.size;
            let RenderState { device, queue, .. } = &self.state;
            let row = (4 * w).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("screen"),
                size: u64::from(row) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                self.target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                self.target.size(),
            );
            queue.submit([encoder.finish()]);
            let (tx, rx) = mpsc::channel();
            let slice = buffer.slice(..);
            slice.map_async(wgpu::MapMode::Read, move |result| _ = tx.send(result));
            self.wait();
            rx.recv().expect("an answer").expect("the picture");
            let mapped = slice.get_mapped_range().expect("the picture");
            let rows = mapped.chunks(row as usize);
            let pixels = rows
                .flat_map(|row| row[..4 * w as usize].to_vec())
                .collect();
            image::RgbaImage::from_raw(w, h, pixels).expect("image")
        }

        /// Until the graphics card has done all that it was given.
        pub fn wait(&self) {
            let polled = self.state.device.poll(wgpu::PollType::wait_indefinitely());
            polled.expect("the graphics card");
        }
    }
}
