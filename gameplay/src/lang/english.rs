pub const GOTARMOR: &str = "Picked up the armor.";
pub const GOTMEGA: &str = "Picked up the MegaArmor!";
pub const GOTHTHBONUS: &str = "Picked up a health bonus.";
pub const GOTARMBONUS: &str = "Picked up an armor bonus.";
pub const GOTSTIM: &str = "Picked up a stimpack.";
pub const GOTMEDINEED: &str = "Picked up a medikit that you REALLY need!";
pub const GOTMEDIKIT: &str = "Picked up a medikit.";
pub const GOTSUPER: &str = "Supercharge!";

pub const GOTBLUECARD: &str = "Picked up a blue keycard.";
pub const GOTYELWCARD: &str = "Picked up a yellow keycard.";
pub const GOTREDCARD: &str = "Picked up a red keycard.";
pub const GOTBLUESKUL: &str = "Picked up a blue skull key.";
pub const GOTYELWSKUL: &str = "Picked up a yellow skull key.";
pub const GOTREDSKULL: &str = "Picked up a red skull key.";

pub const GOTINVUL: &str = "Invulnerability!";
pub const GOTBERSERK: &str = "Berserk!";
pub const GOTINVIS: &str = "Partial Invisibility";
pub const GOTSUIT: &str = "Radiation Shielding Suit";
pub const GOTMAP: &str = "Computer Area Map";
pub const GOTVISOR: &str = "Light Amplification Visor";
pub const GOTMSPHERE: &str = "MegaSphere!";

pub const GOTCLIP: &str = "Picked up a clip.";
pub const GOTCLIPBOX: &str = "Picked up a box of bullets.";
pub const GOTROCKET: &str = "Picked up a rocket.";
pub const GOTROCKBOX: &str = "Picked up a box of rockets.";
pub const GOTCELL: &str = "Picked up an energy cell.";
pub const GOTCELLBOX: &str = "Picked up an energy cell pack.";
pub const GOTSHELLS: &str = "Picked up 4 shotgun shells.";
pub const GOTSHELLBOX: &str = "Picked up a box of shotgun shells.";
pub const GOTBACKPACK: &str = "Picked up a backpack full of ammo!";

pub const GOTBFG9000: &str = "You got the BFG9000!  Oh, yes.";
pub const GOTCHAINGUN: &str = "You got the chaingun!";
pub const GOTCHAINSAW: &str = "A chainsaw!  Find some meat!";
pub const GOTLAUNCHER: &str = "You got the rocket launcher!";
pub const GOTPLASMA: &str = "You got the plasma gun!";
pub const GOTSHOTGUN: &str = "You got the shotgun!";
pub const GOTSHOTGUN2: &str = "You got the super shotgun!";

pub const PD_BLUEO: &str = "You need a blue key to activate this object";
pub const PD_REDO: &str = "You need a red key to activate this object";
pub const PD_YELLOWO: &str = "You need a yellow key to activate this object";
pub const PD_BLUEK: &str = "You need a blue key to open this door";
pub const PD_REDK: &str = "You need a red key to open this door";
pub const PD_YELLOWK: &str = "You need a yellow key to open this door";
pub const PD_BLUEC: &str = "You need a blue card to open this door";
pub const PD_REDC: &str = "You need a red card to open this door";
pub const PD_YELLOWC: &str = "You need a yellow card to open this door";
pub const PD_BLUES: &str = "You need a blue skull to open this door";
pub const PD_REDS: &str = "You need a red skull to open this door";
pub const PD_YELLOWS: &str = "You need a yellow skull to open this door";
pub const PD_ANY: &str = "You need a key to open this door";
pub const PD_ALL3: &str = "You need all three keys to open this door";
pub const PD_ALL6: &str = "You need all six keys to open this door";

pub const STSTR_MUS: &str = "Music Change";
pub const STSTR_NOMUS: &str = "IMPOSSIBLE SELECTION";
pub const STSTR_DQDON: &str = "Degreelessness Mode On";
pub const STSTR_DQDOFF: &str = "Degreelessness Mode Off";

pub const STSTR_KFAADDED: &str = "Very Happy Ammo Added";
pub const STSTR_FAADDED: &str = "Ammo (no keys) Added";

pub const STSTR_NCON: &str = "No Clipping Mode ON";
pub const STSTR_NCOFF: &str = "No Clipping Mode OFF";

pub const STSTR_BEHOLD: &str = "inVuln, Str, Inviso, Rad, Allmap, or Lite-amp";
pub const STSTR_BEHOLDX: &str = "Power-up Toggled";

pub const STSTR_CHOPPERS: &str = "... doesn't suck - GM";
pub const STSTR_CLEV: &str = "Changing Level...";

// Options menu
pub const OPT_TITLE: &str = "OPTIONS";

pub const OPT_SOUND: &str = "SOUND..";
pub const OPT_SFX_VOL: &str = "SFX VOLUME";
pub const OPT_MUS_VOL: &str = "MUSIC VOLUME";
pub const OPT_MUS_TYPE: &str = "MUSIC TYPE";
pub const OPT_MUS_OPL2: &str = "OPL2";
pub const OPT_MUS_OPL3: &str = "OPL3";
pub const OPT_MUS_GUS: &str = "GUS";

pub const OPT_VIDEO: &str = "VIDEO..";
pub const OPT_MODE: &str = "MODE";
pub const OPT_MODE_WINDOWED: &str = "WINDOWED";
pub const OPT_MODE_BORDERLESS: &str = "BORDERLESS";
pub const OPT_MODE_EXCLUSIVE: &str = "EXCLUSIVE";
pub const OPT_VSYNC: &str = "VSYNC";

pub const OPT_GRAPHICS: &str = "GRAPHICS..";
pub const OPT_RENDERER: &str = "RENDERER";
#[cfg(feature = "software25d")]
pub const OPT_REND_CLASSIC: &str = "CLASSIC";
#[cfg(feature = "software3d")]
pub const OPT_REND_SOFT3D: &str = "SOFTWARE 3D";
#[cfg(feature = "wgpu3d")]
pub const OPT_REND_HARD3D: &str = "HARDWARE 3D";
#[cfg(feature = "wgpu3dbsp")]
pub const OPT_REND_HARD3DBSP: &str = "HARDWARE 3D BSP";
pub const OPT_FRAME_INTERP: &str = "INTERPOLATION";
#[cfg(feature = "wgpu3d")]
pub const OPT_DYNAMIC_SKY: &str = "DYNAMIC SKY";
pub const OPT_VOXELS: &str = "VOXELS";
pub const OPT_CRT_GAMMA: &str = "CRT GAMMA";
pub const OPT_LIGHT_GAMMA: &str = "LIGHT GAMMA";
pub const OPT_SHOW_FPS: &str = "SHOW FPS";
pub const OPT_HEALTH_BLEED: &str = "HEALTH BLEED";
pub const OPT_MENU_DIM: &str = "DIM MENU BG";
pub const OPT_END_GAME: &str = "END GAME";
pub const OPT_MESSAGES: &str = "MESSAGES";
pub const OPT_DETAIL: &str = "GRAPHIC DETAIL";
pub const OPT_NATIVE_UI: &str = "NATIVE UI";
pub const OPT_NATIVE_WORLD: &str = "NATIVE WORLD";
pub const OPT_ON_VR: &str = "ON (VR)";
pub const OPT_DETAIL_HIGH: &str = "HIGH";
pub const OPT_DETAIL_LOW: &str = "LOW";

pub const OPT_INPUT: &str = "INPUT SETUP..";
pub const OPT_MOUSE_SENS: &str = "MOUSE SENSITIVITY";
pub const OPT_INVERT_Y: &str = "INVERT Y AXIS";
pub const OPT_FREE_LOOK_SHOOT: &str = "FREE-LOOK AIM";

pub const OPT_HUD: &str = "HUD SETUP..";
pub const OPT_HUD_SIZE: &str = "SIZE";
pub const OPT_HUD_SIZE_FULL: &str = "FULLSCREEN";
pub const OPT_HUD_SIZE_BAR: &str = "STATUSBAR";
pub const OPT_HUD_WIDTH: &str = "WIDTH";
pub const OPT_HUD_WIDTH_CLASSIC: &str = "CLASSIC";
pub const OPT_HUD_WIDTH_WIDE: &str = "WIDESCREEN";
pub const OPT_HUD_MSG_MODE: &str = "MESSAGES";
pub const OPT_HUD_MSG_OFF: &str = "OFF";
pub const OPT_HUD_MSG_STACK: &str = "STACK";
pub const OPT_HUD_MSG_OVER: &str = "OVERWRITE";
pub const OPT_HUD_MSG_TIME: &str = "MSG TIME";

pub const OPT_VR: &str = "HEADSET..";
pub const OPT_VR_DISPLAY: &str = "OUTPUT";
pub const OPT_VR_DISPLAY_WINDOW: &str = "WINDOW";
pub const OPT_VR_DISPLAY_HEADSET: &str = "HEADSET";
pub const OPT_VR_LOCOMOTION: &str = "MOVEMENT";
pub const OPT_VR_MOVEMENT: &str = "MOVEMENT..";
pub const OPT_VR_LOCO_TELEPORT: &str = "WARP";
pub const OPT_VR_LOCO_SMOOTH: &str = "SMOOTH";
pub const OPT_VR_WARP_STYLE: &str = "WARP STYLE";
pub const OPT_VR_WARP_DASH_AIM: &str = "DASH + AIM";
pub const OPT_VR_WARP_DASH: &str = "DASH";
pub const OPT_VR_WARP_ACTIVATION: &str = "AIM CONTROL";
pub const OPT_VR_WARP_LEFT_TRIGGER: &str = "LEFT TRIGGER";
pub const OPT_VR_WARP_LEFT_STICK: &str = "LEFT STICK FWD";
pub const OPT_VR_WARP_RIGHT_STICK: &str = "RIGHT STICK FWD";
pub const OPT_VR_DASH_DISTANCE: &str = "DASH DISTANCE";
pub const OPT_VR_DASH_WALK: &str = "WALK";
pub const OPT_VR_DASH_RUN: &str = "RUN";
pub const OPT_VR_SNAP_TURN: &str = "SNAP TURN";
pub const OPT_VR_SNAP_30: &str = "30 DEGREES";
pub const OPT_VR_SNAP_45: &str = "45 DEGREES";
pub const OPT_VR_HIDE_HUD: &str = "HIDE HUD";
pub const OPT_VR_SHOW_HANDS: &str = "SHOW HANDS";
pub const OPT_VR_HUD_DIST: &str = "HUD DISTANCE";
pub const OPT_VR_HUD_WIDTH: &str = "HUD WIDTH";
pub const OPT_VR_HUD_PITCH: &str = "HUD HEIGHT";
pub const OPT_VR_WEAPON_SCALE: &str = "WEAPON SIZE";

pub const OPT_APPLY: &str = "APPLY";
pub const OPT_ON: &str = "ON";
pub const OPT_OFF: &str = "OFF";
pub const OPT_RESTART: &str = "RESTART REQUIRED";
