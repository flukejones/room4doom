//! The teleport aim curve, shared by the gameplay clip and the renderer draw.
//!
//! Both sides must trace the same parabola or the arc would land somewhere the
//! player did not aim at, so the curve lives here rather than in either.

use glam::Vec3;

/// Furthest a teleport reaches: 5 m at Doom's 32 units per metre.
pub const MAX_TELEPORT_RANGE: f32 = 160.0;

/// Doom's gravity in units per second squared — 1 unit per tic² at 35 tics.
pub const TELEPORT_GRAVITY: f32 = 1225.0;
/// Flatten vertical travel without changing horizontal speed or the range cap.
pub const TELEPORT_VERTICAL_SCALE: f32 = 0.5;

/// √(`MAX_TELEPORT_RANGE` · `TELEPORT_GRAVITY`): the launch speed at which a 45°
/// aim just reaches maximum range.
pub const TELEPORT_SPEED: f32 = 442.72;

/// Flight time sampled before the arc is abandoned — a 45° launch's time to fall
/// back to launch height, by which point it has covered `MAX_TELEPORT_RANGE`.
pub const TELEPORT_FLIGHT_SECS: f32 = 0.511;

/// The aim curve at `t` seconds: launched from `origin` along unit `dir` at
/// `speed`, with vertical travel flattened by [`TELEPORT_VERTICAL_SCALE`]. Z is up.
#[inline]
pub fn ballistic_point(origin: Vec3, dir: Vec3, speed: f32, t: f32) -> Vec3 {
    let fall = 0.5 * TELEPORT_GRAVITY * t * t;
    let travel = dir * speed * t;
    origin
        + Vec3::new(
            travel.x,
            travel.y,
            (travel.z - fall) * TELEPORT_VERTICAL_SCALE,
        )
}
