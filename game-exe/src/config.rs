//! User configuration options.

use crate::CLIOptions;
use gameplay::dirs::config_dir;
use gamestate_traits::ConfigKey;
use input::config::InputConfig;
use log::{error, info, warn};
use nanoserde::{DeRon, SerRon};

fn pretty_ron(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth: usize = 0;
    let mut in_string = false;
    let indent = "    ";
    for c in compact.chars() {
        if c == '"' {
            in_string = !in_string;
            out.push(c);
            continue;
        }
        if in_string {
            out.push(c);
            continue;
        }
        match c {
            '(' => {
                out.push(c);
                out.push('\n');
                depth += 1;
                for _ in 0..depth {
                    out.push_str(indent);
                }
            }
            ')' => {
                out.push('\n');
                depth = depth.saturating_sub(1);
                for _ in 0..depth {
                    out.push_str(indent);
                }
                out.push(c);
            }
            ',' => {
                out.push(c);
                out.push('\n');
                for _ in 0..depth {
                    out.push_str(indent);
                }
            }
            _ => out.push(c),
        }
    }
    out.push('\n');
    out
}

/// GUS memory size for Timidity configuration. Retained as a config knob
/// for future MIDI backends; not currently consumed by any active sound
/// backend (rodio uses an SF2 directly).
#[derive(Debug, Default, Copy, Clone, DeRon, SerRon)]
pub enum GusMemSize {
    M256Kb,
    M512Kb,
    M768Kb,
    M1024Kb,
    #[default]
    Perfect,
}
use std::fs::{File, OpenOptions, create_dir};
use std::io::{Error as IoError, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;

const LOG_TAG: &str = "UserConfig";

/// Search for an IWAD in the config directory. Checks for doom2.wad,
/// doom.wad, doom1.wad in that order (case-insensitive).
fn find_iwad() -> String {
    let dir = config_dir();
    let candidates = ["doom2.wad", "doom.wad", "doom1.wad"];
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let files: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        for candidate in candidates {
            if files.iter().any(|f| f.eq_ignore_ascii_case(candidate)) {
                return dir.join(candidate).to_string_lossy().to_string();
            }
        }
    }
    String::new()
}

/// Find the first `voxel_*.pk3` file in the config directory.
fn find_voxel_pk3() -> String {
    let dir = config_dir();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("voxel_") && name.ends_with(".pk3") {
                return name.to_string();
            }
        }
    }
    String::new()
}

fn get_cfg_file() -> PathBuf {
    let dir = config_dir();
    if !dir.exists()
        && let Err(e) = create_dir(&dir)
    {
        warn!(target: LOG_TAG, "Couldn't create config dir {dir:?}: {e}");
    }
    dir.join("user.toml")
}

/// `#[repr(u8)]` natural order: a disabled renderer's variant is removed and the
/// later ones shift down, so the discriminant always matches the menu cycle's
/// option index (built from the same feature gates, in the same order).
#[derive(Debug, PartialEq, PartialOrd, Clone, Copy, DeRon, SerRon)]
#[repr(u8)]
pub enum RenderType {
    /// Purely software (software25d).
    #[cfg(feature = "software25d")]
    Software,
    /// Full 3D software rendering.
    #[cfg(feature = "software3d")]
    Software3D,
    /// Hardware GPU rendering. Requires the `display-wgpu` backend.
    #[cfg(feature = "wgpu3d")]
    Wgpu3D,
    /// Hardware GPU rendering with a CPU BSP front-end (frustum culling +
    /// in-walk entity collection). Requires the `display-wgpu` backend.
    #[cfg(feature = "wgpu3dbsp")]
    Wgpu3DBsp,
}

impl Default for RenderType {
    fn default() -> Self {
        #[cfg(feature = "software3d")]
        return Self::Software3D;
        #[cfg(all(not(feature = "software3d"), feature = "software25d"))]
        return Self::Software;
        #[cfg(all(
            not(feature = "software3d"),
            not(feature = "software25d"),
            feature = "wgpu3d"
        ))]
        return Self::Wgpu3D;
    }
}

impl FromStr for RenderType {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let unsupported = || IoError::new(ErrorKind::Unsupported, "renderer not built in");
        match s.to_ascii_lowercase().as_str() {
            #[cfg(feature = "software25d")]
            "software" => Ok(Self::Software),
            #[cfg(feature = "software3d")]
            "software3d" => Ok(Self::Software3D),
            #[cfg(feature = "wgpu3d")]
            "wgpu3d" => Ok(Self::Wgpu3D),
            #[cfg(feature = "wgpu3dbsp")]
            "wgpu3dbsp" => Ok(Self::Wgpu3DBsp),
            _ => Err(unsupported()),
        }
    }
}

impl From<RenderType> for render_backend::RenderType {
    fn from(val: RenderType) -> Self {
        match val {
            #[cfg(feature = "software25d")]
            RenderType::Software => Self::Software,
            #[cfg(feature = "software3d")]
            RenderType::Software3D => Self::Software3D,
            #[cfg(feature = "wgpu3d")]
            RenderType::Wgpu3D => Self::Wgpu3D,
            #[cfg(feature = "wgpu3dbsp")]
            RenderType::Wgpu3DBsp => Self::Wgpu3DBsp,
        }
    }
}

/// Surface pixel format. Selects the surface element type `P` on the SDL2 path
/// (`Rgb888` → `u32`, `Rgb565` → `u16`); the winit providers are u32-only and
/// ignore it. Renderers always write final pixels (no index/resolve pass).
#[derive(Debug, Default, PartialEq, PartialOrd, Clone, Copy, DeRon, SerRon)]
pub enum PixelMode {
    #[default]
    Rgb888,
    Rgb565,
}

impl FromStr for PixelMode {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "888" | "rgb888" | "u32" => Ok(Self::Rgb888),
            "565" | "rgb565" | "u16" => Ok(Self::Rgb565),
            _ => Err(IoError::new(ErrorKind::Unsupported, "Invalid pixel mode")),
        }
    }
}

/// Damage/bonus/radsuit tint style. `Vanilla` = discrete PLAYPAL steps;
/// `Smooth` = continuous Quake-style cshift blend.
#[derive(Debug, Default, PartialEq, PartialOrd, Clone, Copy, DeRon, SerRon)]
pub enum PaletteFade {
    #[default]
    Vanilla,
    Smooth,
}

impl FromStr for PaletteFade {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "vanilla" => Ok(Self::Vanilla),
            "smooth" => Ok(Self::Smooth),
            _ => Err(IoError::new(ErrorKind::Unsupported, "Invalid palette fade")),
        }
    }
}

impl From<PaletteFade> for pic_data::PaletteFade {
    fn from(val: PaletteFade) -> Self {
        match val {
            PaletteFade::Vanilla => Self::Vanilla,
            PaletteFade::Smooth => Self::Smooth,
        }
    }
}

/// A single post-process effect (wgpu backend). Chained in order. Consumed only
/// by the winit display path.
#[cfg(any(feature = "display-softbuffer", feature = "display-wgpu"))]
#[derive(Debug, PartialEq, Eq, Clone, Copy, DeRon, SerRon)]
pub enum PostEffect {
    Stretch,
    Crt,
}

#[cfg(any(feature = "display-softbuffer", feature = "display-wgpu"))]
impl FromStr for PostEffect {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "stretch" => Ok(Self::Stretch),
            "crt" => Ok(Self::Crt),
            _ => Err(IoError::new(ErrorKind::Unsupported, "Invalid post effect")),
        }
    }
}

/// Parse a comma-separated post chain (e.g. `"crt"`, `"stretch,crt"`). `"none"`
/// or empty yields an empty chain (backend defaults to nearest-neighbour
/// stretch). Unknown names are an error.
#[cfg(any(feature = "display-softbuffer", feature = "display-wgpu"))]
pub fn parse_post_chain(s: &str) -> Result<Vec<PostEffect>, IoError> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|p| p.trim().parse::<PostEffect>())
        .collect()
}

/// Window display mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum WindowMode {
    Windowed,
    /// Borderless desktop fullscreen.
    #[default]
    Borderless,
    /// Exclusive fullscreen with video mode switching.
    Exclusive,
}

impl FromStr for WindowMode {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "windowed" => Ok(Self::Windowed),
            "borderless" => Ok(Self::Borderless),
            "exclusive" => Ok(Self::Exclusive),
            _ => Err(IoError::new(
                ErrorKind::Unsupported,
                "Invalid window mode (windowed, borderless, exclusive)",
            )),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum HudWidth {
    Classic,
    #[default]
    Widescreen,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum HudMsgMode {
    Off,
    #[default]
    Stack,
    Overwrite,
}

#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum MusicType {
    #[default]
    OPL2,
    OPL3,
    GUS,
}

impl FromStr for MusicType {
    type Err = IoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "opl2" => Ok(Self::OPL2),
            "opl3" => Ok(Self::OPL3),
            "gus" => Ok(Self::GUS),
            _ => Err(IoError::new(ErrorKind::Unsupported, "Invalid Music type")),
        }
    }
}

/// How far one snap turn rotates the player. Snap rather than smooth: a
/// view that turns while the head is still is the usual cause of
/// simulator sickness.
#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum SnapTurn {
    #[default]
    Deg30,
    Deg45,
}

/// How the player moves around the map in a headset.
#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum Locomotion {
    /// Move by aiming a warp or flicking the stick for a short dash.
    #[default]
    Teleport,
    /// Walk on the stick, as a monitor does.
    Smooth,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum WarpStyle {
    /// Aim warps with sideways and backward stick dashes. Keep the saved name
    /// so existing headset preferences remain readable.
    #[default]
    Aim,
    Dash,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum WarpActivation {
    #[default]
    LeftTrigger,
    LeftStickForward,
    RightStickForward,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum DashDistance {
    Walk,
    #[default]
    Run,
}

/// Where finished frames go. Orthogonal to [`RenderType`], which is how
/// the player view is drawn: a headset renders through `Wgpu3D` like the
/// window does, it just wants two views and owns the frame clock.
#[derive(Debug, Default, Clone, Copy, PartialEq, DeRon, SerRon)]
pub enum Display {
    #[default]
    Window,
    /// An OpenXR runtime, falling back to the window if none answers.
    Headset,
}

/// Where one of the headset's virtual screens floats.
#[derive(Debug, Clone, Copy, PartialEq, DeRon, SerRon)]
pub struct PanelConfig {
    /// Distance in front of the viewer, centimetres.
    pub distance_cm: i32,
    /// Angle the panel subtends, whole degrees.
    pub width_deg: i32,
    /// Panel centre relative to eye level, whole degrees; negative is below.
    pub pitch_deg: i32,
}

/// Headset settings; only read when [`Display::Headset`] is selected.
///
/// Every field added after a config file could already exist carries a serde
/// default: a missing one otherwise fails the whole parse, and the file is then
/// rewritten from defaults, silently losing every other setting with it.
#[derive(Debug, Clone, Copy, PartialEq, DeRon, SerRon)]
pub struct VrConfig {
    #[nserde(default)]
    pub locomotion: Locomotion,
    #[nserde(default)]
    pub warp_style: WarpStyle,
    #[nserde(default)]
    pub warp_activation: WarpActivation,
    #[nserde(default)]
    pub dash_distance: DashDistance,
    pub snap_turn: SnapTurn,
    /// Leave the statusbar and messages undrawn. Not the weapon — that is a
    /// world object on the player's hand.
    pub hide_hud: bool,
    /// Draw the tracked hand skeletons in the world.
    #[nserde(default)]
    pub show_hands: bool,
    /// Near panel the statusbar and messages ride, held to the head.
    #[nserde(default_with = "default_hud_panel")]
    pub hud_panel: PanelConfig,
    /// Larger panel for menus, intermission and finale, held to the facing.
    #[nserde(default_with = "default_screen_panel")]
    pub screen_panel: PanelConfig,
    /// Map units per weapon-sprite pixel, ×1000.
    #[nserde(default_with = "default_weapon_scale")]
    pub weapon_scale: i32,
}

fn default_weapon_scale() -> i32 {
    75
}

fn default_hud_panel() -> PanelConfig {
    PanelConfig {
        distance_cm: 200,
        width_deg: 75,
        pitch_deg: -10,
    }
}

fn default_screen_panel() -> PanelConfig {
    PanelConfig {
        distance_cm: 270,
        width_deg: 75,
        pitch_deg: 5,
    }
}

impl Default for VrConfig {
    fn default() -> Self {
        Self {
            locomotion: Locomotion::default(),
            warp_style: WarpStyle::default(),
            warp_activation: WarpActivation::default(),
            dash_distance: DashDistance::default(),
            snap_turn: SnapTurn::default(),
            hide_hud: false,
            show_hands: true,
            hud_panel: default_hud_panel(),
            screen_panel: default_screen_panel(),
            weapon_scale: default_weapon_scale(),
        }
    }
}

#[derive(Debug, Default, Clone, DeRon, SerRon)]
pub struct UserConfig {
    pub iwad: String,
    pub width: u32,
    pub height: u32,
    pub window_mode: WindowMode,
    pub vsync: bool,
    pub refresh_rate: u32,
    pub hi_res: bool,
    #[nserde(default)]
    pub native_ui: bool,
    #[nserde(default)]
    pub native_world: bool,
    pub renderer: RenderType,
    pub sfx_vol: i32,
    pub mus_vol: i32,
    pub music_type: MusicType,
    pub gus_mem_size: GusMemSize,
    pub input: InputConfig,
    pub frame_interpolation: bool,
    /// wgpu3d procedural cloud sky instead of the static SKY1 texture.
    pub dynamic_sky: bool,
    pub crt_gamma: bool,
    /// wgpu3d diminishing-light row->intensity gamma, stored ×100 (50..=150).
    pub light_gamma: i32,
    pub voxels: bool,
    pub voxels_path: String,
    pub show_fps: bool,
    pub menu_dim: bool,
    pub hud_size: i32,
    pub hud_width: HudWidth,
    pub hud_msg_mode: HudMsgMode,
    pub hud_msg_time: i32,
    pub health_bleed: bool,
    pub mouse_sensitivity: i32,
    pub invert_y: bool,
    /// Shoot where the view looks rather than through vanilla auto-aim.
    #[nserde(default)]
    pub free_look_shoot: bool,
    pub sf2_path: String,
    /// Defaulted so a config written before headsets existed still loads
    /// instead of being discarded and rewritten.
    #[nserde(default)]
    pub display: Display,
    #[nserde(default)]
    pub vr: VrConfig,
}

impl UserConfig {
    pub fn resolution_options(&self) -> render_backend::ResolutionOptions {
        render_backend::ResolutionOptions {
            hi_res: self.hi_res,
            native_ui: self.native_ui,
            native_world: self.native_world,
        }
    }

    /// Load config from the default path. Missing file returns defaults; parse
    /// errors panic.
    pub fn load() -> Self {
        let path = get_cfg_file();

        let mut file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.clone())
        {
            Ok(file) => file,
            Err(e) => {
                warn!(target: LOG_TAG, "Couldn't open config {path:?}: {e} — using defaults");
                return Self::default_config();
            }
        };
        let mut buf = String::new();
        // Read+write handle reused below to write defaults; can't use fs::read_to_string.
        #[allow(clippy::verbose_file_reads, reason = "handle reused for write-back")]
        if let Ok(read_len) = file.read_to_string(&mut buf) {
            if read_len == 0 {
                return Self::create_default(&mut file);
            } else {
                if let Ok(data) = Self::deserialize_ron(&buf) {
                    info!(target: LOG_TAG, "Loaded user config file: {path:?}");
                    return data;
                }
                warn!("Could not deserialise {path:?} recreating config");
            }
        }
        Self::create_default(&mut file)
    }

    /// The in-memory default config, with auto-detected IWAD/voxel paths.
    /// Does not touch the filesystem.
    fn default_config() -> Self {
        Self {
            width: 640,
            height: 480,
            hi_res: true,
            window_mode: WindowMode::Borderless,
            vsync: true,
            sfx_vol: 80,
            mus_vol: 70,
            frame_interpolation: true,
            menu_dim: true,
            hud_width: HudWidth::Classic,
            hud_msg_time: 2,
            health_bleed: true,
            mouse_sensitivity: 5,
            invert_y: false,
            free_look_shoot: false,
            light_gamma: 120,
            sf2_path: "gm.sf2".to_owned(),
            voxels_path: find_voxel_pk3(),
            iwad: find_iwad(),
            ..Self::default()
        }
    }

    fn create_default(file: &mut File) -> Self {
        let config = Self::default_config();
        let data = pretty_ron(&config.serialize_ron());
        if let Err(e) = file.write_all(data.as_bytes()) {
            warn!(target: LOG_TAG, "Could not write default config: {e}");
        } else {
            info!("Saved default user config to {:?}", get_cfg_file());
        }
        config
    }

    pub fn write(&self) {
        let mut file = match File::create(get_cfg_file()) {
            Ok(file) => file,
            Err(e) => {
                warn!(target: LOG_TAG, "Couldn't open config for writing: {e}");
                return;
            }
        };
        let data = pretty_ron(&self.serialize_ron());
        file.write_all(data.as_bytes())
            .unwrap_or_else(|err| error!("Could not write config: {err}"));
    }

    pub fn to_config_array(&self) -> [i32; ConfigKey::KeyCount as usize] {
        let mut a = [0i32; ConfigKey::KeyCount as usize];
        a[ConfigKey::SfxVolume as usize] = self.sfx_vol;
        a[ConfigKey::MusVolume as usize] = self.mus_vol;
        a[ConfigKey::MusicType as usize] = match self.music_type {
            MusicType::OPL2 => 0,
            MusicType::OPL3 => 1,
            MusicType::GUS => 2,
        };
        a[ConfigKey::WindowMode as usize] = match self.window_mode {
            WindowMode::Windowed => 0,
            WindowMode::Borderless => 1,
            WindowMode::Exclusive => 2,
        };
        a[ConfigKey::VSync as usize] = self.vsync as i32;
        a[ConfigKey::Renderer as usize] = self.renderer as u8 as i32;
        a[ConfigKey::HiRes as usize] = self.hi_res as i32;
        a[ConfigKey::NativeUi as usize] = i32::from(self.native_ui);
        a[ConfigKey::NativeWorld as usize] = i32::from(self.native_world);
        a[ConfigKey::FrameInterpolation as usize] = self.frame_interpolation as i32;
        a[ConfigKey::DynamicSky as usize] = self.dynamic_sky as i32;
        a[ConfigKey::Voxels as usize] = self.voxels as i32;
        a[ConfigKey::CrtGamma as usize] = self.crt_gamma as i32;
        a[ConfigKey::LightGamma as usize] = self.light_gamma;
        a[ConfigKey::ShowFps as usize] = self.show_fps as i32;
        a[ConfigKey::MenuDim as usize] = self.menu_dim as i32;
        a[ConfigKey::HudSize as usize] = self.hud_size;
        a[ConfigKey::HudWidth as usize] = match self.hud_width {
            HudWidth::Classic => 0,
            HudWidth::Widescreen => 1,
        };
        a[ConfigKey::HudMsgMode as usize] = match self.hud_msg_mode {
            HudMsgMode::Off => 0,
            HudMsgMode::Stack => 1,
            HudMsgMode::Overwrite => 2,
        };
        a[ConfigKey::HudMsgTime as usize] = self.hud_msg_time;
        a[ConfigKey::HealthBleed as usize] = self.health_bleed as i32;
        a[ConfigKey::MouseSensitivity as usize] = self.mouse_sensitivity;
        a[ConfigKey::InvertY as usize] = self.invert_y as i32;
        a[ConfigKey::FreeLookShoot as usize] = self.free_look_shoot as i32;
        a[ConfigKey::VrDisplay as usize] = match self.display {
            Display::Window => 0,
            Display::Headset => 1,
        };
        a[ConfigKey::VrLocomotion as usize] = match self.vr.locomotion {
            Locomotion::Teleport => 0,
            Locomotion::Smooth => 1,
        };
        a[ConfigKey::VrWarpStyle as usize] = match self.vr.warp_style {
            WarpStyle::Aim => 0,
            WarpStyle::Dash => 1,
        };
        a[ConfigKey::VrWarpActivation as usize] = match self.vr.warp_activation {
            WarpActivation::LeftTrigger => 0,
            WarpActivation::LeftStickForward => 1,
            WarpActivation::RightStickForward => 2,
        };
        a[ConfigKey::VrDashDistance as usize] = match self.vr.dash_distance {
            DashDistance::Walk => 0,
            DashDistance::Run => 1,
        };
        a[ConfigKey::VrSnapTurn as usize] = match self.vr.snap_turn {
            SnapTurn::Deg30 => 0,
            SnapTurn::Deg45 => 1,
        };
        a[ConfigKey::VrHideHud as usize] = self.vr.hide_hud as i32;
        a[ConfigKey::VrShowHands as usize] = self.vr.show_hands as i32;
        a[ConfigKey::VrHudDistance as usize] = self.vr.hud_panel.distance_cm;
        a[ConfigKey::VrHudWidth as usize] = self.vr.hud_panel.width_deg;
        a[ConfigKey::VrHudPitch as usize] = self.vr.hud_panel.pitch_deg;
        a[ConfigKey::VrWeaponScale as usize] = self.vr.weapon_scale;
        a
    }

    pub fn apply_config_array(&mut self, vals: &[i32; ConfigKey::KeyCount as usize]) {
        self.sfx_vol = vals[ConfigKey::SfxVolume as usize];
        self.mus_vol = vals[ConfigKey::MusVolume as usize];
        self.music_type = match vals[ConfigKey::MusicType as usize] {
            1 => MusicType::OPL3,
            2 => MusicType::GUS,
            _ => MusicType::OPL2,
        };
        self.window_mode = match vals[ConfigKey::WindowMode as usize] {
            1 => WindowMode::Borderless,
            2 => WindowMode::Exclusive,
            _ => WindowMode::Windowed,
        };
        self.vsync = vals[ConfigKey::VSync as usize] != 0;
        // The stored value is the `#[repr(u8)]` discriminant; match it against the
        // compiled variants' discriminants (gated in the same order as the enum).
        self.renderer = match vals[ConfigKey::Renderer as usize] {
            #[cfg(feature = "software25d")]
            v if v == RenderType::Software as i32 => RenderType::Software,
            #[cfg(feature = "software3d")]
            v if v == RenderType::Software3D as i32 => RenderType::Software3D,
            #[cfg(feature = "wgpu3d")]
            v if v == RenderType::Wgpu3D as i32 => RenderType::Wgpu3D,
            #[cfg(feature = "wgpu3dbsp")]
            v if v == RenderType::Wgpu3DBsp as i32 => RenderType::Wgpu3DBsp,
            _ => RenderType::default(),
        };
        self.hi_res = vals[ConfigKey::HiRes as usize] != 0;
        self.native_ui = vals[ConfigKey::NativeUi as usize] != 0;
        self.native_world = vals[ConfigKey::NativeWorld as usize] != 0;
        self.frame_interpolation = vals[ConfigKey::FrameInterpolation as usize] != 0;
        self.dynamic_sky = vals[ConfigKey::DynamicSky as usize] != 0;
        self.voxels = vals[ConfigKey::Voxels as usize] != 0;
        self.crt_gamma = vals[ConfigKey::CrtGamma as usize] != 0;
        self.light_gamma = vals[ConfigKey::LightGamma as usize];
        self.show_fps = vals[ConfigKey::ShowFps as usize] != 0;
        self.menu_dim = vals[ConfigKey::MenuDim as usize] != 0;
        self.hud_size = vals[ConfigKey::HudSize as usize];
        self.hud_width = match vals[ConfigKey::HudWidth as usize] {
            1 => HudWidth::Widescreen,
            _ => HudWidth::Classic,
        };
        self.hud_msg_mode = match vals[ConfigKey::HudMsgMode as usize] {
            0 => HudMsgMode::Off,
            2 => HudMsgMode::Overwrite,
            _ => HudMsgMode::Stack,
        };
        self.hud_msg_time = vals[ConfigKey::HudMsgTime as usize];
        self.health_bleed = vals[ConfigKey::HealthBleed as usize] != 0;
        self.mouse_sensitivity = vals[ConfigKey::MouseSensitivity as usize];
        self.invert_y = vals[ConfigKey::InvertY as usize] != 0;
        self.free_look_shoot = vals[ConfigKey::FreeLookShoot as usize] != 0;
        self.display = match vals[ConfigKey::VrDisplay as usize] {
            1 => Display::Headset,
            _ => Display::Window,
        };
        self.vr.locomotion = match vals[ConfigKey::VrLocomotion as usize] {
            1 => Locomotion::Smooth,
            _ => Locomotion::Teleport,
        };
        self.vr.warp_style = match vals[ConfigKey::VrWarpStyle as usize] {
            1 => WarpStyle::Dash,
            _ => WarpStyle::Aim,
        };
        self.vr.warp_activation = match vals[ConfigKey::VrWarpActivation as usize] {
            1 => WarpActivation::LeftStickForward,
            2 => WarpActivation::RightStickForward,
            _ => WarpActivation::LeftTrigger,
        };
        self.vr.dash_distance = match vals[ConfigKey::VrDashDistance as usize] {
            0 => DashDistance::Walk,
            _ => DashDistance::Run,
        };
        self.vr.snap_turn = match vals[ConfigKey::VrSnapTurn as usize] {
            1 => SnapTurn::Deg45,
            _ => SnapTurn::Deg30,
        };
        self.vr.hide_hud = vals[ConfigKey::VrHideHud as usize] != 0;
        self.vr.show_hands = vals[ConfigKey::VrShowHands as usize] != 0;
        self.vr.hud_panel = PanelConfig {
            distance_cm: vals[ConfigKey::VrHudDistance as usize],
            width_deg: vals[ConfigKey::VrHudWidth as usize],
            pitch_deg: vals[ConfigKey::VrHudPitch as usize],
        };
        self.vr.weapon_scale = vals[ConfigKey::VrWeaponScale as usize];
    }

    /// Sync the CLI options and UserOptions with each other
    pub fn sync_cli(&mut self, cli: &mut CLIOptions) {
        info!("Checking CLI options");

        #[cfg(feature = "vr")]
        if cli.vr {
            self.display = Display::Headset;
        }

        if !cli.iwad.is_empty() && cli.iwad != self.iwad {
            cli.iwad.clone_into(&mut self.iwad);
            info!("IWAD changed to: {}", cli.iwad);
        } else {
            if self.iwad.is_empty() {
                self.iwad = find_iwad();
            }
            self.iwad.clone_into(&mut cli.iwad);
        }

        if cli.width != 0 && cli.width != self.width {
            self.width = cli.width;
        } else {
            cli.width = self.width;
        }

        if cli.height != 0 && cli.height != self.height {
            self.height = cli.height;
        } else {
            cli.height = self.height;
        }

        if let Some(h) = cli.hi_res {
            if h != self.hi_res {
                self.hi_res = h;
            }
        } else {
            cli.hi_res = Some(self.hi_res);
        }

        if let Some(renderer) = cli.rendering {
            if renderer != self.renderer {
                self.renderer = renderer;
            }
        } else {
            cli.rendering = Some(self.renderer);
        }

        if let Some(wm) = cli.window_mode {
            if wm != self.window_mode {
                self.window_mode = wm;
            }
        } else {
            cli.window_mode = Some(self.window_mode);
        }

        if let Some(v) = cli.vsync {
            if v != self.vsync {
                self.vsync = v;
            }
        } else {
            cli.vsync = Some(self.vsync);
        }

        if cli.refresh_rate != 0 && cli.refresh_rate != self.refresh_rate {
            self.refresh_rate = cli.refresh_rate;
        } else {
            cli.refresh_rate = self.refresh_rate;
        }

        if let Some(f) = cli.music_type {
            if f != self.music_type {
                self.music_type = f;
            }
        } else {
            cli.music_type = Some(self.music_type);
        }

        if let Some(fi) = cli.frame_interpolation {
            if fi != self.frame_interpolation {
                self.frame_interpolation = fi;
            }
        } else {
            cli.frame_interpolation = Some(self.frame_interpolation);
        }

        if let Some(cg) = cli.crt_gamma {
            if cg != self.crt_gamma {
                self.crt_gamma = cg;
            }
        } else {
            cli.crt_gamma = Some(self.crt_gamma);
        }

        if let Some(path) = &cli.voxels {
            self.voxels_path = path.clone();
            self.voxels = true;
        } else {
            if self.voxels_path.is_empty() {
                self.voxels_path = find_voxel_pk3();
            }
            if !self.voxels_path.is_empty() && self.voxels {
                let p = Path::new(&self.voxels_path);
                let resolved = if p.is_absolute() {
                    self.voxels_path.clone()
                } else {
                    config_dir()
                        .join(&self.voxels_path)
                        .to_string_lossy()
                        .to_string()
                };
                cli.voxels = Some(resolved);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::UserConfig;
    use nanoserde::{DeRon as _, SerRon as _};

    #[test]
    fn native_resolution_settings_round_trip_and_old_configs_default_off() {
        let mut config = UserConfig::default();
        let original = config.serialize_ron();
        let legacy = original
            .replace("native_ui:false,", "")
            .replace("native_world:false,", "");
        assert!(!legacy.contains("native_ui"));
        assert!(!legacy.contains("native_world"));
        let loaded =
            UserConfig::deserialize_ron(&legacy).expect("pre-native-resolution config loads");
        assert!(!loaded.native_ui && !loaded.native_world);
        config.native_ui = true;
        config.native_world = true;
        let mut restored =
            UserConfig::deserialize_ron(&config.serialize_ron()).expect("settings round trip");
        assert!(restored.native_ui && restored.native_world);
        restored.native_ui = false;
        restored.native_world = false;
        restored.apply_config_array(&config.to_config_array());
        assert!(restored.native_ui && restored.native_world);
    }
}

#[cfg(test)]
mod vr_tests {
    use super::{DashDistance, Locomotion, UserConfig, WarpActivation, WarpStyle};
    use nanoserde::{DeRon as _, SerRon as _};

    #[test]
    fn warp_settings_round_trip_and_legacy_configs_preserve_preferences() {
        let mut config = UserConfig::default();
        config.vr.locomotion = Locomotion::Smooth;
        let legacy = config
            .serialize_ron()
            .replace("warp_style:Aim,", "")
            .replace("warp_activation:LeftTrigger,", "")
            .replace("dash_distance:Run,", "");
        assert!(!legacy.contains("warp_style"));
        assert!(!legacy.contains("warp_activation"));
        assert!(!legacy.contains("dash_distance"));
        let loaded = UserConfig::deserialize_ron(&legacy).expect("older config loads");
        assert_eq!(loaded.vr.locomotion, Locomotion::Smooth);
        assert_eq!(loaded.vr.warp_style, WarpStyle::Aim);
        assert_eq!(loaded.vr.warp_activation, WarpActivation::LeftTrigger);
        assert_eq!(loaded.vr.dash_distance, DashDistance::Run);
        config.vr.warp_style = WarpStyle::Dash;
        config.vr.warp_activation = WarpActivation::RightStickForward;
        config.vr.dash_distance = DashDistance::Walk;
        let mut restored =
            UserConfig::deserialize_ron(&config.serialize_ron()).expect("warp settings round trip");
        assert_eq!(restored.vr, config.vr);
        restored.vr = super::VrConfig::default();
        restored.apply_config_array(&config.to_config_array());
        assert_eq!(restored.vr, config.vr);
    }
}
