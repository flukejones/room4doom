pub const FORWARDMOVE: [i32; 2] = [0x19, 0x32];
pub const SIDEMOVE: [i32; 2] = [0x18, 0x28];
pub const ANGLETURN: [i16; 3] = [640, 1280, 320]; // + slow turn

pub const MAXPLMOVE: i32 = FORWARDMOVE[1];

pub const SLOWTURNTICS: i32 = 6;

pub const BASELOOKDIRMIN: i16 = 110;
pub const BASELOOKDIRMAX: i16 = 90;

/// Vertical look (pitch) range, in pixel units. Derived once per renderer
/// build from the hi-res flag and held as construction data — never global
/// mutable state.
#[derive(Copy, Clone, Debug)]
pub struct LookDirs {
    /// Max downward pitch.
    pub min: i16,
    /// Max upward pitch; also the pitch-zero centre offset.
    pub max: i16,
    /// Total number of look directions (`1 + min + max`).
    pub count: i16,
}

impl LookDirs {
    pub const fn new(hi_res: bool) -> Self {
        let (min, max) = if hi_res {
            (BASELOOKDIRMIN * 2, BASELOOKDIRMAX * 2)
        } else {
            (BASELOOKDIRMIN, BASELOOKDIRMAX)
        };
        Self {
            min,
            max,
            count: 1 + min + max,
        }
    }
}

pub struct ButtonCode {
    // Press "Fire".
    pub bt_attack: u8,
    // Use button, to open doors, activate switches.
    pub bt_use: u8,

    // Flag: game-exe events, not really buttons.
    pub bt_special: u8,
    pub bt_specialmask: u8,

    // Flag, weapon change pending.
    // If true, the next 3 bits hold weapon num.
    pub bt_change: u8,
    /// Cycle owned weapons. With this flag, bt_change selects next (set)
    /// or previous (clear), instead of interpreting the weapon-number bits.
    pub bt_cycle: u8,
    // The 3bit weapon mask and shift, convenience.
    pub bt_weaponmask: u8,
    pub bt_weaponshift: u8,

    // Pause the game-exe.
    pub bts_pause: u8,
    // Save the game-exe at each console.
    pub bts_savegame: u8,

    // Savegame slot numbers
    //  occupy the second byte of buttons.
    pub bts_savemask: u8,
    pub bts_saveshift: u8,
}

pub const TIC_CMD_BUTTONS: ButtonCode = ButtonCode {
    // Press "Fire".
    bt_attack: 1,
    // Use button, to open doors, activate switches.
    bt_use: 2,

    // Flag: game-exe events, not really buttons.
    bt_special: 128,
    bt_specialmask: 3,

    // Flag, weapon change pending.
    // If true, the next 3 bits hold weapon num.
    bt_change: 4,
    bt_cycle: 64,
    // The 3bit weapon mask and shift, convenience.
    bt_weaponmask: (8 + 16 + 32),
    bt_weaponshift: 3,

    // Pause the game-exe.
    bts_pause: 1,
    // Save the game-exe at each console.
    bts_savegame: 2,

    // Savegame slot numbers
    //  occupy the second byte of buttons.
    bts_savemask: (4 + 8 + 16),
    bts_saveshift: 2,
};

/// The data sampled per tick (single player)
/// and transmitted to other peers (multiplayer).
/// Mainly movements/button commands per game-exe tick,
/// plus a checksum for internal state consistency.
// G_BuildTiccmd
#[derive(Default, Copy, Clone)]
pub struct TicCmd {
    /// *2048 for move
    pub forwardmove: i8,
    /// *2048 for move
    pub sidemove: i8,
    /// <<16 for angle delta
    pub angleturn: i16,
    /// checks for net game-exe
    pub consistancy: i16,
    pub chatchar: u8,
    pub buttons: u8,
    pub lookdir: i16,
}

impl TicCmd {
    pub const fn new() -> Self {
        Self {
            forwardmove: 0,
            sidemove: 0,
            angleturn: 0,
            consistancy: 0,
            chatchar: 0,
            buttons: 0,
            lookdir: 0,
        }
    }
}
