//! winit `ApplicationHandler`-based game loop.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

// nanoseconds per millihertz (1e9 ns/s × 1000 mhz/hz) for refresh-rate →
// frame-interval conversion
const NANOS_PER_MILLIHERTZ: u64 = 1_000_000_000_000;

use doom_ui::{Finale, GameMenu, Intermission, Messages, Statusbar};
use gamestate::Game;
use gamestate::subsystems::GameSubsystem;
use gamestate_traits::{ConfigTraits as _, SubsystemTrait as _};
use input::InputState;
use log::{info, warn};
#[cfg(feature = "display-wgpu")]
use render_backend::PostEffect;
use render_backend::{ActiveBackend, RenderStack};

#[cfg(feature = "display-wgpu")]
use crate::config::PostEffect as ConfigPostEffect;
use crate::config::WindowMode;
#[cfg(feature = "vr")]
use crate::config::{Display, SnapTurn};

/// The display backend for the winit loop (always `u32` surface).
type WinitBackend = ActiveBackend<u32>;

use render_common::STBAR_HEIGHT;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use crate::CLIOptions;
use crate::cheats::Cheats;
use crate::d_main::d_display;
use crate::d_main::{input_responder, load_voxels, run_game_tic, update_sound};
use crate::timestep::TimeStep;

/// Create the appropriate render surface for the active feature.
#[cfg(feature = "display-wgpu")]
fn new_backend(
    window: Arc<Window>,
    vsync: bool,
    post: &[crate::config::PostEffect],
    #[cfg(feature = "vr")] headset: Option<vr::Session>,
) -> WinitBackend {
    let chain = post
        .iter()
        .map(|p| match p {
            ConfigPostEffect::Stretch => PostEffect::Stretch,
            ConfigPostEffect::Crt => PostEffect::Crt,
        })
        .collect();

    #[cfg(feature = "vr")]
    if let Some(session) = headset {
        return render_backend::new_vr(window, session, chain);
    }

    render_backend::new_wgpu(window, vsync, chain)
}

#[cfg(all(feature = "display-softbuffer", not(feature = "display-wgpu")))]
fn new_backend(
    window: Arc<Window>,
    _vsync: bool,
    _post: &[crate::config::PostEffect],
) -> WinitBackend {
    render_backend::new_softbuffer(window)
}

/// All game state owned by the winit event loop.
pub struct DoomApp {
    game: Game,
    input: InputState,
    cheats: Cheats,
    timestep: TimeStep,
    /// "FPS N", refreshed once per second; drawn when ShowFps is on.
    fps_text: String,
    // winit drives softbuffer/pixels, both u32-only. (565 is sdl2-only.)
    render_backend: Option<RenderStack<u32>>,
    menu: Option<GameMenu>,
    machines: GameSubsystem<Intermission, Statusbar, Messages, Finale>,
    options: CLIOptions,
    window: Option<Arc<Window>>,
    /// Frame interval for vsync pacing. `None` = uncapped.
    frame_interval: Option<Duration>,
    /// Target instant for the next frame when vsync is active.
    next_frame: Instant,
    voxel_manager: Option<Arc<pic_data::VoxelManager>>,
    user_config: crate::config::UserConfig,
    /// Parsed post-process chain (wgpu backend); empty = stretch only.
    post: Vec<crate::config::PostEffect>,
    #[cfg(feature = "vr")]
    vr: crate::vr_bridge::VrBridge,
    /// Whether the menu was showing at the last tic.
    menu_active: bool,
}

impl DoomApp {
    fn refresh_render_target(&mut self) {
        let rt = self
            .render_backend
            .as_mut()
            .expect("render target initialized");
        if !rt.reconfigure(
            self.user_config.resolution_options(),
            self.user_config.renderer.into(),
        ) {
            return;
        }
        rt.set_statusbar_height(if self.user_config.hud_size == 1 {
            STBAR_HEIGHT
        } else {
            0
        });
        if self.user_config.voxels
            && let Some(manager) = &self.voxel_manager
        {
            rt.set_voxel_manager(manager.clone());
        }
        if let Some(menu) = self.menu.as_mut() {
            menu.set_render_context(rt.is_hardware_renderer(), rt.eye_count() > 1);
        }
    }

    /// Create the app with game state ready. Window is created on `resumed`.
    pub fn new(
        game: Game,
        input: InputState,
        options: CLIOptions,
        user_config: crate::config::UserConfig,
    ) -> Self {
        let machines = GameSubsystem {
            statusbar: Statusbar::new(game.game_type.mode, &game.wad_data),
            intermission: Intermission::new(game.game_type.mode, &game.wad_data, &game.umapinfo),
            hud_msgs: Messages::new(&game.wad_data),
            finale: Finale::new(&game.wad_data),
        };
        let voxel_manager = load_voxels(
            &options,
            &game.wad_data,
            game.game_type.mode,
            game.pic_data.pwad_sprite_overrides(),
        );
        let post = match options.post.as_deref() {
            Some(s) => crate::config::parse_post_chain(s).unwrap_or_else(|e| {
                warn!("ignoring --post: {e}");
                Vec::new()
            }),
            None => Vec::new(),
        };
        // CLI `-r` overrides the saved renderer so every Screen rebuild
        // (resize, config change) reads one source of truth.
        let mut user_config = user_config;
        if let Some(rendering) = options.rendering {
            user_config.renderer = rendering;
        }
        log::info!("Renderer: {:?}", user_config.renderer);
        Self {
            game,
            input,
            cheats: Cheats::new(),
            timestep: TimeStep::new(),
            fps_text: String::new(),
            render_backend: None,
            menu: None,
            machines,
            options,
            window: None,
            frame_interval: None,
            next_frame: Instant::now(),
            voxel_manager,
            user_config,
            post,
            #[cfg(feature = "vr")]
            vr: crate::vr_bridge::VrBridge::default(),
            menu_active: false,
        }
    }

    /// Opens a session on `runtime` when the config selects the headset. Any
    /// failure resets the saved display to a borderless window.
    #[cfg(feature = "vr")]
    fn open_headset(&mut self, runtime: Result<vr::Runtime, vr::VrError>) -> Option<vr::Session> {
        if self.user_config.display != Display::Headset {
            if let Err(e) = runtime {
                info!("no OpenXR headset: {e}");
            }
            return None;
        }
        let snap = match self.user_config.vr.snap_turn {
            SnapTurn::Deg30 => vr::SnapTurn::Deg30,
            SnapTurn::Deg45 => vr::SnapTurn::Deg45,
        };
        match runtime.and_then(|runtime| vr::Session::new(runtime, snap)) {
            Ok(session) => Some(session),
            Err(e) => {
                warn!("headset unavailable ({e}); display reset to a borderless window");
                self.user_config.display = Display::Window;
                self.user_config.window_mode = WindowMode::Borderless;
                self.options.window_mode = Some(WindowMode::Borderless);
                self.game.config_values = self.user_config.to_config_array();
                self.user_config.write();
                None
            }
        }
    }
}

impl ApplicationHandler for DoomApp {
    #[expect(
        clippy::cast_precision_loss,
        reason = "screen, input and game-state values deliberately retain their established numeric widths and rounding"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "keep related UI setup and event dispatch together in their execution order"
    )]
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        // Decided before the window exists: a failed headset resets its mode.
        #[cfg(feature = "vr")]
        let runtime = vr::Runtime::open("room4doom");
        #[cfg(feature = "vr")]
        let headset_found = runtime.is_ok();
        #[cfg(feature = "vr")]
        let headset = self.open_headset(runtime);

        let req_w = self.options.width;
        let req_h = self.options.height;

        let mut attrs = Window::default_attributes()
            .with_title("ROOM4DOOM")
            .with_inner_size(winit::dpi::PhysicalSize::new(req_w, req_h));

        let wm = self.options.window_mode.unwrap_or(WindowMode::Windowed);
        match wm {
            WindowMode::Windowed => {}
            WindowMode::Borderless => {
                attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            }
            WindowMode::Exclusive => {
                let req_hz = self.options.refresh_rate * 1000;
                let monitor = event_loop
                    .primary_monitor()
                    .or_else(|| event_loop.available_monitors().next());
                let mode = monitor.and_then(|mon| {
                    let modes: Vec<_> = mon.video_modes().collect();
                    if modes.is_empty() {
                        return None;
                    }
                    let best = modes
                        .iter()
                        .min_by_key(|m| {
                            let dw = m.size().width as i64 - req_w as i64;
                            let dh = m.size().height as i64 - req_h as i64;
                            let dist = dw * dw + dh * dh;
                            let hz_dist = if req_hz > 0 {
                                let dz = m.refresh_rate_millihertz() as i64 - req_hz as i64;
                                dz * dz
                            } else {
                                -(m.refresh_rate_millihertz() as i64)
                            };
                            (dist, hz_dist)
                        })
                        .unwrap();
                    let sz = best.size();
                    let hz = best.refresh_rate_millihertz();
                    if sz.width != req_w || sz.height != req_h || (req_hz > 0 && hz != req_hz) {
                        warn!(
                            "No exact match for {}x{}@{}Hz, using {}x{}@{:.1}Hz. Available:",
                            req_w,
                            req_h,
                            if req_hz > 0 { req_hz / 1000 } else { 0 },
                            sz.width,
                            sz.height,
                            hz as f32 / 1000.0
                        );
                        let mut by_res: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
                        for m in &modes {
                            let s = m.size();
                            let rates = by_res.entry((s.width, s.height)).or_default();
                            let r = m.refresh_rate_millihertz();
                            if !rates.contains(&r) {
                                rates.push(r);
                            }
                        }
                        for ((w, h), rates) in &by_res {
                            let hz: Vec<_> = rates
                                .iter()
                                .map(|r| format!("{:.1}", *r as f32 / 1000.0))
                                .collect();
                            info!("  {}x{} @ {}Hz", w, h, hz.join(", "));
                        }
                    } else {
                        info!(
                            "Exclusive fullscreen: {}x{}@{:.1}Hz",
                            sz.width,
                            sz.height,
                            hz as f32 / 1000.0
                        );
                    }
                    Some(best.clone())
                });
                let fullscreen = mode
                    .map(winit::window::Fullscreen::Exclusive)
                    .unwrap_or(winit::window::Fullscreen::Borderless(None));
                attrs = attrs.with_fullscreen(Some(fullscreen));
            }
        }
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create winit window"),
        );

        window.set_cursor_visible(false);
        window
            .set_cursor_grab(winit::window::CursorGrabMode::Confined)
            .or_else(|_| window.set_cursor_grab(winit::window::CursorGrabMode::Locked))
            .expect("failed to grab cursor");

        let vsync = self.options.vsync.unwrap_or(true);
        // With the wgpu backend, vsync is handled by the GPU present mode — wgpu
        // blocks in render() until vblank. Adding a winit-level frame interval on
        // top double-throttles and can cause white frames.
        let use_winit_interval = vsync && !cfg!(feature = "display-wgpu");
        if use_winit_interval {
            let monitor = window
                .current_monitor()
                .or_else(|| event_loop.primary_monitor())
                .or_else(|| event_loop.available_monitors().next());
            let refresh_mhz = monitor
                .and_then(|m| m.video_modes().map(|v| v.refresh_rate_millihertz()).max())
                .unwrap_or(60_000);
            let interval = Duration::from_nanos(NANOS_PER_MILLIHERTZ / refresh_mhz as u64);
            info!(
                "vsync: frame interval {:.2}ms ({:.1}Hz)",
                interval.as_secs_f64() * 1000.0,
                refresh_mhz as f64 / 1000.0
            );
            self.frame_interval = Some(interval);
            self.next_frame = Instant::now();
        } else if vsync {
            info!("vsync: GPU present mode (pixels/wgpu)");
            self.frame_interval = None;
        } else {
            info!("vsync disabled, uncapped frame rate");
            self.frame_interval = None;
        }

        let backend = new_backend(
            window.clone(),
            self.options.vsync.unwrap_or(true),
            &self.post,
            #[cfg(feature = "vr")]
            headset,
        );

        let mut render_backend = RenderStack::new(
            self.user_config.resolution_options(),
            backend,
            self.user_config.renderer.into(),
        );
        if self.user_config.hud_size == 1 {
            render_backend.set_statusbar_height(STBAR_HEIGHT);
        }
        self.input
            .events
            .set_mouse_scale((self.user_config.mouse_sensitivity, 1));
        self.input.events.set_invert_y(self.user_config.invert_y);
        if let Some(vm) = &self.voxel_manager {
            render_backend.set_voxel_manager(vm.clone());
        }
        let mut menu = GameMenu::new(self.game.game_type.mode, &self.game.wad_data);
        #[cfg(feature = "vr")]
        if !headset_found {
            menu.hide_headset_page();
        }
        menu.set_render_context(
            render_backend.is_hardware_renderer(),
            render_backend.eye_count() > 1,
        );
        menu.init(&self.game);

        if let Some(name) = self.options.demo.clone() {
            self.game.start_demo(name);
        } else if self.options.episode.is_none() && self.options.map.is_none() {
            self.game.start_title();
        }
        info!("Started title sequence");

        self.render_backend = Some(render_backend);
        self.menu = Some(menu);
        self.window = Some(window);
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "screen, input and game-state values deliberately retain their established numeric widths and rounding"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "keep related UI setup and event dispatch together in their execution order"
    )]
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::KeyboardInput {
                event,
                ..
            } => {
                if let PhysicalKey::Code(wk) = event.physical_key
                    && let Some(kc) = input::winit_keycode_to_keycode(wk)
                {
                    match event.state {
                        ElementState::Pressed if !event.repeat => {
                            let menu = self.menu.as_mut().expect("menu not initialized");
                            let consumed = input_responder(
                                kc,
                                &mut self.game,
                                menu,
                                &mut self.machines,
                                &mut self.cheats,
                            );
                            if consumed {
                                self.input.events.unset_kb(kc);
                            } else {
                                self.input.events.set_kb(kc);
                            }
                        }
                        ElementState::Released => {
                            self.input.events.unset_kb(kc);
                        }
                        ElementState::Pressed => {}
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button,
                ..
            } => {
                if let Some(mb) = input::winit_mousebutton_to_mousebtn(button) {
                    match state {
                        ElementState::Pressed => self.input.events.set_mb(mb),
                        ElementState::Released => self.input.events.unset_mb(mb),
                    }
                }
            }
            WindowEvent::Resized(_) => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if !self.game.running() {
                    event_loop.exit();
                    return;
                }

                self.refresh_render_target();
                {
                    let rt = self
                        .render_backend
                        .as_mut()
                        .expect("render target not initialized");
                    let menu = self.menu.as_mut().expect("menu not initialized");

                    #[cfg(feature = "vr")]
                    let head = self.vr.run(
                        rt,
                        &mut self.game,
                        &mut self.input,
                        menu,
                        &mut self.machines,
                        &mut self.cheats,
                        &self.user_config,
                        self.menu_active,
                    );
                    #[cfg(not(feature = "vr"))]
                    let head = render_common::HeadFrame::default();

                    self.timestep.run_this(|| {
                        self.menu_active =
                            run_game_tic(&mut self.game, &mut self.input, menu, &mut self.machines);
                    });

                    let frac = if self.user_config.frame_interpolation {
                        self.timestep.frac()
                    } else {
                        1.0
                    };
                    update_sound(&self.game);
                    #[cfg(feature = "wgpu3d")]
                    {
                        rt.set_light_gamma(self.user_config.light_gamma as f32 / 100.0);
                        rt.set_dynamic_sky(self.user_config.dynamic_sky);
                    }
                    let fps = if self.user_config.show_fps {
                        self.fps_text.as_str()
                    } else {
                        ""
                    };
                    d_display(
                        rt,
                        menu,
                        &mut self.machines,
                        &mut self.game,
                        frac,
                        fps,
                        self.user_config.vr.hide_hud,
                        head,
                    );
                }

                if self.game.is_config_dirty() {
                    let old = self.user_config.clone();
                    self.user_config
                        .apply_config_array(&self.game.config_snapshot());
                    if let Some(rt) = self.render_backend.as_ref() {
                        let (w, h) = rt.window_size();
                        self.user_config.width = w;
                        self.user_config.height = h;
                    }
                    self.user_config.write();
                    self.game.clear_config_dirty();

                    if old.crt_gamma != self.user_config.crt_gamma {
                        self.game.pic_data.set_crt_gamma(self.user_config.crt_gamma);
                    }

                    if old.window_mode != self.user_config.window_mode
                        && let Some(rt) = self.render_backend.as_mut()
                    {
                        let mode = self.game.config_snapshot()
                            [gamestate_traits::ConfigKey::WindowMode as usize];
                        rt.set_fullscreen(mode as u8);
                    }

                    if old.voxels != self.user_config.voxels {
                        if self.user_config.voxels {
                            if self.voxel_manager.is_none() {
                                self.voxel_manager = load_voxels(
                                    &self.options,
                                    &self.game.wad_data,
                                    self.game.game_type.mode,
                                    self.game.pic_data.pwad_sprite_overrides(),
                                );
                            }
                            if let Some(vm) = &self.voxel_manager
                                && let Some(rt) = self.render_backend.as_mut()
                            {
                                rt.set_voxel_manager(vm.clone());
                            }
                        } else if let Some(rt) = self.render_backend.as_mut() {
                            rt.clear_voxel_manager();
                        }
                    }

                    if old.music_type != self.user_config.music_type {
                        let type_val = self.game.config_values
                            [gamestate_traits::ConfigKey::MusicType as usize];
                        if let Ok(music_type) = sound_common::MusicType::try_from(type_val) {
                            if let Err(e) = self
                                .game
                                .sound_cmd
                                .send(sound_common::SoundAction::SetMusicType(music_type))
                            {
                                warn!("Could not set music type, sound thread gone: {e}");
                            }
                            self.game.replay_current_music();
                        } else {
                            log::warn!("Invalid MusicType config value: {type_val}");
                        }
                    }

                    if old.mouse_sensitivity != self.user_config.mouse_sensitivity {
                        self.input
                            .events
                            .set_mouse_scale((self.user_config.mouse_sensitivity, 1));
                    }
                    if old.invert_y != self.user_config.invert_y {
                        self.input.events.set_invert_y(self.user_config.invert_y);
                    }

                    if old.hud_size != self.user_config.hud_size {
                        let bar_h = if self.user_config.hud_size == 1 {
                            STBAR_HEIGHT
                        } else {
                            0
                        };
                        if let Some(rt) = self.render_backend.as_mut() {
                            rt.set_statusbar_height(bar_h);
                        }
                    }
                }

                if let Some(fd) = self.timestep.frame_rate() {
                    self.fps_text = format!("FPS {}", fd.frames);
                    coarse_prof::write(&mut std::io::stdout()).unwrap();
                }

                if let Some(interval) = self.frame_interval {
                    self.next_frame += interval;
                    // Prevent spiral if we fell behind.
                    let now = Instant::now();
                    if self.next_frame < now {
                        self.next_frame = now;
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
                } else if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "screen, input and game-state values deliberately retain their established numeric widths and rounding"
    )]
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion {
            delta,
        } = event
        {
            let xrel = self.input.events.apply_mouse_accel(delta.0 as f32) as i32;
            let yrel = self.input.events.apply_mouse_accel(delta.1 as f32) as i32;
            self.input.events.apply_mouse_sensitivity((xrel, yrel));
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if self.frame_interval.is_some() {
            // Vsync: WaitUntil handles wakeup timing. request_redraw was
            // already issued by the NewEvents/WaitCancelled path below.
            return;
        }
        // Uncapped: redraw as fast as possible.
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if self.frame_interval.is_some()
            && matches!(
                cause,
                winit::event::StartCause::ResumeTimeReached { .. } | winit::event::StartCause::Init
            )
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }
}
