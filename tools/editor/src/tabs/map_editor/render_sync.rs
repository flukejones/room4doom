//! Scene reconciliation and the camera, light, BSP-replay and hover deadlines of a map tab.
use std::mem;
use std::time::{Duration, Instant};

use ui_common::appearance::CanvasColors;

use super::{MapTab, preview};
use crate::app::preferences::BspAnimPref;
use crate::app::session::Session;
use crate::bsp_anim;
use crate::level_editor::state::Damage;
use crate::render::sync;

const LIGHT_TIC: Duration = Duration::from_millis(1000 / 35);
const CAMERA_TIC: Duration = Duration::from_millis(16);

/// Logical-to-physical ratio after the viewport rounds to whole device pixels.
fn ratio(tab: &MapTab) -> f32 {
    let scale = tab.pixel_ratio.max(1.);
    let [width, _] = tab.editor.camera.viewport();
    if width > 0. {
        (width * scale).round().max(1.) / width
    } else {
        1.
    }
}

pub(super) fn apply_damage(
    tab: &mut MapTab,
    session: &mut Session,
    colours: &CanvasColors,
    damage: Damage,
) {
    if damage == Damage::None {
        return;
    }
    bsp_anim::clear(&mut tab.bsp_anim, &mut tab.render);
    tab.bsp_deadline = None;
    let ratio = ratio(tab);
    let lights = sync::apply_damage(
        &mut tab.editor,
        &mut tab.render,
        session,
        colours,
        damage,
        ratio,
    );
    if damage == Damage::Overlay {
        return;
    }
    if sync::refresh_light_anim(
        &tab.editor,
        &mut tab.render,
        session.prefs.light_anim,
        lights,
    ) {
        tab.light_deadline
            .get_or_insert_with(|| Instant::now() + LIGHT_TIC);
    } else {
        tab.light_deadline = None;
    }
    if tab.editor.camera.needs_ease() {
        tab.camera_deadline = Some(Instant::now() + CAMERA_TIC);
    }
}

pub(super) fn play_build(
    tab: &mut MapTab,
    session: &Session,
    colours: &CanvasColors,
    events: Vec<rbsp::BuildEvent>,
) {
    let mode = session.prefs.bsp_anim;
    if mode == BspAnimPref::Off || events.is_empty() {
        return;
    }
    tab.light_deadline = None;
    tab.bsp_deadline = None;
    let ratio = ratio(tab);
    bsp_anim::start(
        &mut tab.bsp_anim,
        &mut tab.render,
        colours,
        ratio,
        events,
        mode,
        tab.anim_keep_all,
    );
    tab.bsp_interval = Duration::from_millis(
        tab.anim_interval_ms
            .clamp(bsp_anim::MIN_INTERVAL_MS, bsp_anim::MAX_INTERVAL_MS),
    );
    if mode == BspAnimPref::Timed && tab.bsp_anim.is_some() {
        tab.bsp_deadline = Some(Instant::now() + tab.bsp_interval);
    }
}

pub(super) fn tick(tab: &mut MapTab, session: &mut Session, colours: &CanvasColors, now: Instant) {
    let deferred = mem::replace(&mut tab.deferred, Damage::None);
    tab.apply(session, colours, deferred);
    preview::tick(tab, session, now);
    if tab.camera_deadline.is_some_and(|deadline| now >= deadline) {
        let more = tab.editor.ease_camera();
        tab.camera_deadline = more.then_some(now + CAMERA_TIC);
        let ratio = ratio(tab);
        sync::regrid(&tab.editor, &mut tab.render, colours, ratio);
    }
    if tab.light_deadline.is_some_and(|deadline| now >= deadline) {
        let animate = session.prefs.light_anim && tab.bsp_anim.is_none();
        let more = animate && sync::light_tic(&tab.editor, &mut tab.render);
        tab.light_deadline = more.then_some(now + LIGHT_TIC);
    }
    if tab.bsp_deadline.is_some_and(|deadline| now >= deadline) {
        let finished = bsp_anim::advance(&mut tab.bsp_anim, &mut tab.render);
        tab.bsp_deadline = (!finished).then_some(now + tab.bsp_interval);
    }
}
