use crate::InfoType;

/// Generated-code names for an absent state and an absent sound.
const NO_STATE: &str = "StateNum::None";
const NO_SFX: &str = "SfxName::None";

#[rustfmt::skip]
pub fn state_to_string(name: &str, info: &InfoType) -> String {
    format!(
        r"
    StateData {{ // {name}
        sprite: SpriteNum::{sprite},
        frame: {frame},
        tics: {tics},
        action: {action},
        next_state: {next_state},
        misc1: {misc1},
        misc2: {misc2},
    }},",
        sprite = info.get("sprite").expect("State requires sprite name"),
        frame = info.get("frame").expect("State requires frame"),
        tics = info.get("tics").expect("State requires tics"),
        action = info.get("action").expect("State requires action"),
        next_state = info
            .get("next_state")
            .expect("State requires next_state name"),
        misc1 = field(info, "misc1", "0"),
        misc2 = field(info, "misc2", "0"),
    )
}

/// `key`'s value, or `default` when the entry is absent.
pub(crate) fn field<'a>(info: &'a InfoType, key: &str, default: &'a str) -> &'a str {
    info.get(key).map_or(default, String::as_str)
}

/// `key`'s symbolic value, with an absent entry or a `0` reading as `none`.
fn symbol<'a>(info: &'a InfoType, key: &str, none: &'a str) -> &'a str {
    match field(info, key, none) {
        "0" => none,
        name => name,
    }
}

/// Convert a speed value to raw OG Doom i32.
///
/// After `validate_field`, FRACUNIT entries become `"N.0"` (e.g. `20*FRACUNIT`
/// → `"20.0"`). Plain integers remain as-is (e.g. `"8"`). This converts to raw
/// Doom speed:
/// - `"20.0"` → `"1310720"` (20 * 65536)
/// - `"8"` → `"8"`
fn speed_to_raw(s: &str) -> String {
    if let Some(n) = s.strip_suffix(".0") {
        let v: i64 = n
            .parse()
            .expect("speed FRACUNIT multiplier must be integer");
        (v * 65536).to_string()
    } else {
        s.to_owned()
    }
}

pub fn info_to_string(name: &str, info: &InfoType) -> String {
    format!(
        r"
    // {name}
    MapObjInfo {{
        doomednum: {doomednum},
        spawnstate: {spawnstate},
        spawnhealth: {spawnhealth},
        seestate: {seestate},
        seesound: {seesound},
        reactiontime: {reactiontime},
        attacksound: {attacksound},
        painstate: {painstate},
        painchance: {painchance},
        painsound: {painsound},
        meleestate: {meleestate},
        missilestate: {missilestate},
        deathstate: {deathstate},
        xdeathstate: {xdeathstate},
        deathsound: {deathsound},
        speed: {speed},
        radius: {radius},
        height: {height},
        mass: {mass},
        damage: {damage},
        activesound: {activesound},
        flags: {flags},
        raisestate: {raisestate},
    }},",
        doomednum = field(info, "doomednum", "-1"),
        spawnstate = symbol(info, "spawnstate", NO_STATE),
        // OG default spawnhealth is 1000 (items, decorations, etc.)
        spawnhealth = field(info, "spawnhealth", "1000"),
        seestate = symbol(info, "seestate", NO_STATE),
        seesound = symbol(info, "seesound", NO_SFX),
        reactiontime = field(info, "reactiontime", "8"),
        attacksound = symbol(info, "attacksound", NO_SFX),
        painstate = symbol(info, "painstate", NO_STATE),
        painchance = field(info, "painchance", "0"),
        painsound = symbol(info, "painsound", NO_SFX),
        meleestate = symbol(info, "meleestate", NO_STATE),
        missilestate = symbol(info, "missilestate", NO_STATE),
        deathstate = symbol(info, "deathstate", NO_STATE),
        xdeathstate = symbol(info, "xdeathstate", NO_STATE),
        deathsound = symbol(info, "deathsound", NO_SFX),
        speed = info
            .get("speed")
            .map_or_else(|| "0".to_owned(), |n| speed_to_raw(n)),
        radius = field(info, "radius", "20.0"),
        height = field(info, "height", "16.0"),
        mass = field(info, "mass", "100"),
        damage = field(info, "damage", "0"),
        activesound = symbol(info, "activesound", NO_SFX),
        flags = field(info, "flags", "MapObjFlag::empty()"),
        raisestate = symbol(info, "raisestate", NO_STATE),
    )
}

#[cfg(test)]
mod tests {
    use crate::{parse_data, read_file};
    use std::path::Path;

    #[test]
    fn test_info() {
        let data = read_file(Path::new("multigen.txt"));
        let data = parse_data(&data);

        let plasma = &data.mobj_info["MT_PLASMA"];
        assert_eq!(plasma.get("spawnstate").unwrap(), "StateNum::PLASBALL");
        assert_eq!(plasma.get("deathstate").unwrap(), "StateNum::PLASEXP");

        let mobj = &data.mobj_info["MT_MISC0"];
        assert_eq!(mobj.get("doomednum").unwrap(), "2018");
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::ARM1");

        let mobj = &data.mobj_info["MT_MISC12"];
        assert_eq!(mobj.get("doomednum").unwrap(), "2013");
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::SOUL");

        let mobj = &data.mobj_info["MT_INV"];
        assert_eq!(mobj.get("doomednum").unwrap(), "2022");
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::PINV");

        let mobj = &data.mobj_info["MT_MISC17"];
        assert_eq!(mobj.get("doomednum").unwrap(), "2048");
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::AMMO");

        let mobj = &data.mobj_info["MT_MISC26"];
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::CSAW");

        let mobj = &data.mobj_info["MT_MISC54"];
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::MEAT4");

        let mobj = &data.mobj_info["MT_BABY"];
        assert_eq!(mobj.get("spawnstate").unwrap(), "StateNum::BSPI_STND");
        assert_eq!(mobj.get("seestate").unwrap(), "StateNum::BSPI_SIGHT");
        assert_eq!(mobj.get("painstate").unwrap(), "StateNum::BSPI_PAIN");
        assert_eq!(mobj.get("painchance").unwrap(), "128");
        assert_eq!(mobj.get("radius").unwrap(), "64.0");
        assert_eq!(mobj.get("height").unwrap(), "64.0");
        assert_eq!(mobj.get("mass").unwrap(), "600");
        assert_eq!(mobj.get("raisestate").unwrap(), "StateNum::BSPI_RAISE1");
    }

    #[test]
    fn test_states() {
        let data = read_file(Path::new("multigen.txt"));
        let data = parse_data(&data);

        let state = &data.states["S_BOSS_PAIN"];
        assert_eq!(state.get("frame").unwrap(), "7");
        assert_eq!(state.get("sprite").unwrap(), "BOSS");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::BOSS_PAIN2");

        let state = &data.states["S_BOSS_STND"];
        assert_eq!(state.get("sprite").unwrap(), "BOSS");
        assert_eq!(state.get("frame").unwrap(), "0");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::BOSS_STND2");

        let state = &data.states["S_BOS2_STND"];
        assert_eq!(state.get("sprite").unwrap(), "BOS2");
        assert_eq!(state.get("frame").unwrap(), "0");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::BOS2_STND2");

        let state = &data.states["S_BOS2_STND2"];
        assert_eq!(state.get("sprite").unwrap(), "BOS2");
        assert_eq!(state.get("frame").unwrap(), "1");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::BOS2_STND");

        let state = &data.states["S_TROO_RUN4"];
        assert_eq!(state.get("sprite").unwrap(), "TROO");
        assert_eq!(state.get("frame").unwrap(), "1");
        assert_eq!(state.get("tics").unwrap(), "3");
        assert_eq!(state.get("action").unwrap(), "ActionId::AChase");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::TROO_RUN5");

        let state = &data.states["S_BRBALL1"];
        assert_eq!(state.get("sprite").unwrap(), "BAL7");
        assert_eq!(state.get("frame").unwrap(), "32768");
        assert_eq!(state.get("next_state").unwrap(), "StateNum::BRBALL2");

        let state = &data.states["S_BRBALL2"];
        assert_eq!(state.get("sprite").unwrap(), "BAL7");
        assert_eq!(state.get("frame").unwrap(), "32769");
    }
}
