//! Hover and click texture previews of the wall or sector under the pointer.
use std::time::{Duration, Instant};

use editor_core::geom::line_length;
use editor_core::{LineKey, SectorKey};
use iced::widget::image::Handle;

use super::MapTab;
use crate::app::preferences::PreviewMode;
use crate::app::session::Session;
use crate::gfx::{WallBand, render_flat_square, render_wall};
use crate::level_editor::pick3d::PickKind;
use crate::level_editor::preview::side_bands;
use crate::level_editor::state::{DragState, SectorFill};
use crate::level_editor::tool::{SelectMode, Tool};

const CURSOR_OFFSET: f32 = 18.;
const MIN_SECTOR_SIDE: f32 = 32.;

pub(crate) struct WallSide {
    pub(crate) image: Handle,
    pub(crate) size: [f32; 2],
}

pub(crate) enum Card {
    Wall {
        front: Option<WallSide>,
        back: Option<WallSide>,
    },
    Sector {
        ceiling: Handle,
        floor: Handle,
        side: f32,
    },
}

/// The probed wall or sector, its rendered card and where the card follows the cursor.
#[derive(Default)]
pub(crate) struct Hover {
    line: Option<LineKey>,
    sector: Option<SectorKey>,
    pub(crate) card: Option<Card>,
    pub(crate) at: [f32; 2],
}

fn render_side(
    session: &Session,
    bands: &[WallBand],
    width_world: f32,
    px_per_unit: f32,
    pixel_ratio: f32,
) -> Option<WallSide> {
    let assets = session.assets.as_ref()?;
    let total: f32 = bands.iter().map(|b| b.height).sum();
    Some(WallSide {
        image: render_wall(assets, bands, width_world, px_per_unit * pixel_ratio)?,
        size: [width_world * px_per_unit, total * px_per_unit],
    })
}

fn hoverable(tab: &mut MapTab) -> bool {
    let editor = &tab.editor;
    let ok = matches!(editor.tool, Tool::Select(_) | Tool::Sector)
        && editor.drag == DragState::None
        && editor.map.is_some();
    if !ok {
        tab.document.hover = Hover::default();
        tab.document.hover_deadline = None;
    }
    ok
}

fn probe_target(tab: &mut MapTab, pos: [f32; 2]) -> bool {
    let editor = &tab.editor;
    let (line, sector) = match editor.pick_3d_select(pos, SelectMode::All).map(|h| h.kind) {
        Some(PickKind::Linedef(key)) => (Some(key), None),
        Some(PickKind::Sector(key)) if editor.sector_fill != SectorFill::Texture => {
            (None, Some(key))
        }
        _ => (None, None),
    };
    let changed = line != tab.document.hover.line || sector != tab.document.hover.sector;
    tab.document.hover.line = line;
    tab.document.hover.sector = sector;
    changed
}

fn follow_cursor(tab: &mut MapTab, pos: [f32; 2]) {
    tab.document.hover.at = [pos[0] + CURSOR_OFFSET, pos[1] + CURSOR_OFFSET];
}

pub(super) fn reset(tab: &mut MapTab) {
    tab.document.hover = Hover::default();
    tab.document.hover_deadline = None;
}

pub(super) fn handle_hover(tab: &mut MapTab, session: &mut Session, pos: [f32; 2]) {
    if !hoverable(tab) {
        return;
    }
    match session.prefs.preview_mode {
        PreviewMode::OnClick => {}
        PreviewMode::PinnedCorner => {
            if probe_target(tab, pos) {
                rebuild(tab, session);
            }
        }
        PreviewMode::HoverDelayed => {
            let changed = probe_target(tab, pos);
            follow_cursor(tab, pos);
            if changed {
                tab.document.hover.card = None;
                let delay = f64::from(session.prefs.preview_hover_delay_ms.max(0.)) / 1000.;
                tab.document.hover_deadline = Some(Instant::now() + Duration::from_secs_f64(delay));
            }
        }
    }
}

pub(super) fn handle_pick(tab: &mut MapTab, session: &mut Session, pos: [f32; 2]) {
    if session.prefs.preview_mode != PreviewMode::OnClick || !hoverable(tab) {
        return;
    }
    probe_target(tab, pos);
    rebuild(tab, session);
    follow_cursor(tab, pos);
}

pub(super) fn tick(tab: &mut MapTab, session: &mut Session, now: Instant) {
    if tab
        .document
        .hover_deadline
        .is_none_or(|deadline| now < deadline)
    {
        return;
    }
    tab.document.hover_deadline = None;
    rebuild(tab, session);
}

fn rebuild(tab: &mut MapTab, session: &mut Session) {
    tab.document.hover.card = match tab.document.hover.line {
        Some(line) => wall_card(tab, session, line),
        None => sector_card(tab, session),
    };
}

fn wall_card(tab: &MapTab, session: &mut Session, key: LineKey) -> Option<Card> {
    let map = tab.editor.map.as_ref()?;
    let line = map.lines.get(key)?;
    // Zero-length: bail before width divisions produce inf/NaN.
    let width_world = line_length(map, line).filter(|w| *w > 0.0)?;
    let front_bands = side_bands(map, line, &line.front, true);
    let back_bands = line
        .back
        .as_ref()
        .and_then(|b| side_bands(map, line, b, false));
    if front_bands.is_none() && back_bands.is_none() {
        return None;
    }
    let prefs = &session.prefs;
    let width_factor = if front_bands.is_some() && back_bands.is_some() {
        0.5
    } else {
        1.0
    };
    let (min_w, min_h, max_w, max_h) = (
        prefs.wall_preview_min_w * width_factor,
        prefs.wall_preview_min_h,
        prefs.wall_preview_max_w * width_factor,
        prefs.wall_preview_max_h,
    );
    if !session.ensure_assets() {
        return None;
    }
    // Shared scale: fit tallest band-stack + line length into max box; floor at min.
    let tallest = [&front_bands, &back_bands]
        .into_iter()
        .flatten()
        .map(|bands| bands.iter().map(|b| b.height).sum::<f32>())
        .fold(0.0f32, f32::max);
    if tallest <= 0.0 {
        return None;
    }
    let fit = (max_w / width_world).min(max_h / tallest);
    let floor = (min_w / width_world).min(min_h / tallest);
    let px_per_unit = fit.max(floor);
    let side = |bands: Option<Vec<WallBand>>| {
        let bands = bands?;
        render_side(session, &bands, width_world, px_per_unit, tab.pixel_ratio)
    };
    let front = side(front_bands);
    let back = side(back_bands);
    (front.is_some() || back.is_some()).then_some(Card::Wall {
        front,
        back,
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive logical side becomes a physical texture size"
)]
fn sector_card(tab: &MapTab, session: &mut Session) -> Option<Card> {
    let sector = *tab
        .editor
        .map
        .as_ref()?
        .sectors
        .get(tab.document.hover.sector?)?;
    let prefs = &session.prefs;
    let side = prefs
        .wall_preview_max_w
        .min(prefs.wall_preview_max_h / 2.0)
        .max(MIN_SECTOR_SIDE);
    if !session.ensure_assets() {
        return None;
    }
    let assets = session.assets.as_ref()?;
    let physical = (side * tab.pixel_ratio) as u32;
    Some(Card::Sector {
        ceiling: render_flat_square(assets, sector.ceil_flat, physical),
        floor: render_flat_square(assets, sector.floor_flat, physical),
        side,
    })
}
