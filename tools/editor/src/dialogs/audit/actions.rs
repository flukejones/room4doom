//! Audit scans: the geometric and structural issues of the open map, and the canvas jump to a picked one.

use editor_core::validate::Issue;
use editor_core::{
    ArenaKey as _, EditorMap, GeomIssue, LineKey, SectorKey, VertKey, audit_geometry, validate,
};

use super::AuditDraft;
use crate::level_editor::selection::SelItem;
use crate::level_editor::state::Damage;
use crate::level_editor::{HEAL_TOL, LevelEditorState};
use crate::render::view::WorldRect;

/// The map element an audit row points at.
#[derive(Debug, Clone, Copy)]
pub(crate) enum AuditTarget {
    Line(LineKey),
    Vertex(VertKey),
    Sector(SectorKey),
}

pub(crate) fn refresh(audit: &mut AuditDraft, editor: &LevelEditorState) {
    audit.issues.clear();
    audit.targets.clear();
    if let Some(map) = &editor.map {
        for issue in audit_geometry(map, HEAL_TOL) {
            audit.issues.push(geom_row(&issue));
            audit.targets.push(geom_target(&issue));
        }
        for issue in validate(map) {
            audit.issues.push(issue.to_string());
            audit
                .targets
                .push(AuditTarget::Line(structural_line(&issue)));
        }
    }
}

fn geom_row(issue: &GeomIssue) -> String {
    match *issue {
        GeomIssue::NearCoincidentVertices {
            a,
            b,
        } => format!("vertices {} and {} nearly coincide", a.slot(), b.slot()),
        GeomIssue::UnsplitTJunction {
            line,
            vertex,
        } => format!("line {} not split at vertex {}", line.slot(), vertex.slot()),
        GeomIssue::OverlappingLines {
            a,
            b,
        } => format!("lines {} and {} overlap", a.slot(), b.slot()),
        GeomIssue::OrphanVertex(v) => format!("vertex {} is orphaned", v.slot()),
        GeomIssue::UnusedSector(s) => format!("sector {} is unused", s.slot()),
    }
}

fn geom_target(issue: &GeomIssue) -> AuditTarget {
    match *issue {
        GeomIssue::NearCoincidentVertices {
            a,
            ..
        } => AuditTarget::Vertex(a),
        GeomIssue::UnsplitTJunction {
            vertex,
            ..
        } => AuditTarget::Vertex(vertex),
        GeomIssue::OverlappingLines {
            a,
            ..
        } => AuditTarget::Line(a),
        GeomIssue::OrphanVertex(v) => AuditTarget::Vertex(v),
        GeomIssue::UnusedSector(s) => AuditTarget::Sector(s),
    }
}

fn structural_line(issue: &Issue) -> LineKey {
    match *issue {
        Issue::UnenclosedSide {
            line,
            ..
        }
        | Issue::DegenerateLine {
            line,
        }
        | Issue::TwoSidedWithoutBack {
            line,
        }
        | Issue::BackWithoutTwoSidedFlag {
            line,
        }
        | Issue::StaleRef {
            line,
        } => line,
    }
}

/// Select the picked issue's element and centre the camera on it (zoom kept).
pub(crate) fn jump_to(audit: &AuditDraft, editor: &mut LevelEditorState, index: usize) -> Damage {
    let Some(target) = audit.targets.get(index).copied() else {
        return Damage::None;
    };
    let Some(at) = editor
        .map
        .as_ref()
        .and_then(|map| target_point(map, target))
    else {
        return Damage::None;
    };
    match target {
        AuditTarget::Line(k) => editor.selection.replace(SelItem::Line(k)),
        AuditTarget::Vertex(k) => editor.selection.replace(SelItem::Vertex(k)),
        AuditTarget::Sector(k) => {
            editor.selection.replace(SelItem::Sector(k));
            editor.current_sector = Some(k);
        }
    }
    editor.camera.center_on(WorldRect::point(at[0], at[1]));
    Damage::Edited
}

/// A representative world point for the target; `None` when the key went stale.
fn target_point(map: &EditorMap, target: AuditTarget) -> Option<[f32; 2]> {
    let line_mid = |k: LineKey| {
        let l = map.lines.get(k)?;
        let (p1, p2) = (map.vertices.get(l.v1)?, map.vertices.get(l.v2)?);
        Some([p1.x.midpoint(p2.x), p1.y.midpoint(p2.y)])
    };
    match target {
        AuditTarget::Line(k) => line_mid(k),
        AuditTarget::Vertex(k) => map.vertices.get(k).map(|v| [v.x, v.y]),
        AuditTarget::Sector(k) => {
            let line = map
                .lines
                .iter()
                .find(|(_, l)| l.sides().any(|s| s.sector == Some(k)))
                .map(|(key, _)| key)?;
            line_mid(line)
        }
    }
}
