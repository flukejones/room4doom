//! 2D map layers on an Iced canvas: cached map geometry under a hover and selection overlay.

use glam::Vec2;
use iced::widget::canvas::path::Builder;
use iced::widget::canvas::{Frame, Geometry, Path, Program, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use ui_common::appearance::CanvasColors;

use super::MapViewerApp;
use super::data::ViewSubsector;
use super::query::DragTool;

fn flame_color(idx: u32, alpha: u8) -> Color {
    let mut h = idx.wrapping_mul(0x9E3779B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EBCA6B);
    h ^= h >> 13;
    let hue = (h % 60) as f32;
    let (r, g, b) = if hue < 20.0 {
        (255, (hue / 20.0 * 180.0) as u8, 0)
    } else if hue < 40.0 {
        (255, 180 + ((hue - 20.0) / 20.0 * 75.0) as u8, 0)
    } else {
        (255, 255, ((hue - 40.0) / 20.0 * 120.0) as u8)
    };
    CanvasColors::color([r, g, b, alpha])
}

fn stroke(width: f32, color: Color) -> Stroke<'static> {
    Stroke::default().with_width(width).with_color(color)
}

// Lyon debug-asserts on non-finite coordinates; every path helper here drops them first.
fn point(at: Vec2) -> Option<Point> {
    at.is_finite().then(|| Point::new(at.x, at.y))
}

fn segment(path: &mut Builder, from: Vec2, to: Vec2) {
    if let (Some(from), Some(to)) = (point(from), point(to)) {
        path.move_to(from);
        path.line_to(to);
    }
}

fn polygon(path: &mut Builder, points: impl Iterator<Item = Vec2> + Clone) {
    if points.clone().count() < 3 || !points.clone().all(Vec2::is_finite) {
        return;
    }
    let mut points = points.map(|at| Point::new(at.x, at.y));
    if let Some(first) = points.next() {
        path.move_to(first);
        for at in points {
            path.line_to(at);
        }
        path.close();
    }
}

fn circle(path: &mut Builder, center: Vec2, radius: f32) {
    if let Some(center) = point(center) {
        path.circle(center, radius);
    }
}

impl<M> Program<M> for MapViewerApp {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let center = self.viewport * 0.5;
        vec![
            self.map.draw(renderer, bounds.size(), |frame| {
                self.draw_map(frame, center)
            }),
            self.overlay.draw(renderer, bounds.size(), |frame| {
                self.draw_overlay(frame, center)
            }),
        ]
    }
}

impl MapViewerApp {
    fn outline(&self, path: &mut Builder, ss: &ViewSubsector, vc: Vec2) {
        polygon(
            path,
            ss.vertices.iter().map(|&at| self.map_to_screen(at, vc)),
        );
    }

    fn aabb(&self, path: &mut Builder, ss: &ViewSubsector, vc: Vec2) {
        let (min, max) = (ss.aabb_min, ss.aabb_max);
        polygon(
            path,
            [Vec2::new(min.x, max.y), max, Vec2::new(max.x, min.y), min]
                .into_iter()
                .map(|at| self.map_to_screen(at, vc)),
        );
    }

    fn draw_map(&self, frame: &mut Frame, vc: Vec2) {
        let screen = |at: Vec2| self.map_to_screen(at, vc);
        frame.fill_rectangle(
            Point::ORIGIN,
            frame.size(),
            CanvasColors::color(self.style.back),
        );
        let polygons = || {
            self.data
                .subsectors
                .iter()
                .filter(|ss| ss.vertices.len() >= 3)
        };

        if self.state.show_sectors {
            for ss in polygons() {
                let base = self.data.floor_texture_color[ss.sector_id];
                let peak = base.r.max(base.g).max(base.b).max(1. / 255.);
                let scale = self.data.floor_height_value[ss.sector_id] / peak;
                let color = Color::from_rgb(
                    (base.r * scale).min(1.),
                    (base.g * scale).min(1.),
                    (base.b * scale).min(1.),
                );
                frame.fill(&Path::new(|path| self.outline(path, ss, vc)), color);
            }
        }

        if self.state.show_polygon_fill {
            for (idx, ss) in (0_u32..).zip(&self.data.subsectors) {
                if ss.vertices.len() >= 3 {
                    let fill = Path::new(|path| self.outline(path, ss, vc));
                    frame.fill(&fill, flame_color(idx, 160));
                }
            }
        }

        if self.state.show_map_polygon_edges {
            let edges = Path::new(|path| {
                for ss in &self.data.subsectors {
                    let n = ss.vertices.len();
                    for i in 0..n {
                        segment(
                            path,
                            screen(ss.vertices[i]),
                            screen(ss.vertices[(i + 1) % n]),
                        );
                    }
                }
            });
            let mut edge = self.style.special;
            edge[3] = 200;
            frame.stroke(&edges, stroke(1., CanvasColors::color(edge)));
            if self.state.show_vertices {
                let corners = Path::new(|path| {
                    for &at in self.data.subsectors.iter().flat_map(|ss| &ss.vertices) {
                        circle(path, screen(at), 2.5);
                    }
                });
                frame.fill(&corners, CanvasColors::color(self.style.special));
            }
        }

        if self.state.show_aabb {
            let boxes = Path::new(|path| {
                for ss in polygons() {
                    self.aabb(path, ss, vc);
                }
            });
            frame.stroke(
                &boxes,
                stroke(0.5, CanvasColors::color([255, 100, 255, 60])),
            );
        }

        if self.state.show_linedefs {
            for (two_sided, width, color) in [
                (true, 1.2, self.style.two_sided),
                (false, 1.5, self.style.one_sided),
            ] {
                let lines = Path::new(|path| {
                    for ld in &self.data.linedefs {
                        if ld.is_two_sided == two_sided {
                            segment(path, screen(ld.v1), screen(ld.v2));
                        }
                    }
                });
                frame.stroke(&lines, stroke(width, CanvasColors::color(color)));
            }
        }

        if self.state.show_segments {
            for (two_sided, color) in [(true, [80, 200, 255, 255]), (false, [120, 255, 120, 255])] {
                let segs = Path::new(|path| {
                    for seg in &self.data.segments {
                        if seg.back_sector_id.is_some() != two_sided {
                            continue;
                        }
                        // Inset toward the front side so a two-sided line's segs read as two lines.
                        let dir = (seg.v2 - seg.v1).normalize_or_zero();
                        let inset = Vec2::new(-dir.y, dir.x) * 2.0;
                        let (p1, p2) = (screen(seg.v1 + inset), screen(seg.v2 + inset));
                        segment(path, p1, p2);
                        let back = (p1 - p2).normalize_or_zero();
                        let perp = Vec2::new(-back.y, back.x);
                        segment(path, p2, p2 + (back + perp) * 6.0);
                        segment(path, p2, p2 + (back - perp) * 6.0);
                    }
                });
                frame.stroke(&segs, stroke(1.5, CanvasColors::color(color)));
            }
        }

        if self.state.show_vertices {
            let dots = Path::new(|path| {
                for vx in &self.data.vertices {
                    circle(path, screen(vx.pos), 2.5);
                }
            });
            frame.fill(&dots, CanvasColors::color([180, 180, 255, 200]));
        }
    }

    fn draw_overlay(&self, frame: &mut Frame, vc: Vec2) {
        let screen = |at: Vec2| self.map_to_screen(at, vc);
        let selected = CanvasColors::color(self.style.selected);

        if let Some((ss, edge)) = self
            .state
            .hovered_polygon_edge
            .and_then(|(id, edge)| self.data.subsectors.get(id).map(|ss| (ss, edge)))
            && edge < ss.vertices.len()
        {
            let p1 = screen(ss.vertices[edge]);
            let p2 = screen(ss.vertices[(edge + 1) % ss.vertices.len()]);
            frame.stroke(
                &Path::new(|path| segment(path, p1, p2)),
                stroke(3., selected),
            );
            let ends = Path::new(|path| {
                circle(path, p1, 4.);
                circle(path, p2, 4.);
            });
            frame.fill(&ends, selected);
        }

        if self.state.show_aabb
            && let Some(ss) = self
                .state
                .selected_subsector
                .and_then(|id| self.data.subsectors.get(id))
            && ss.vertices.len() >= 3
        {
            frame.stroke(
                &Path::new(|path| self.aabb(path, ss, vc)),
                stroke(2.5, CanvasColors::color([255, 255, 0, 255])),
            );
        }

        if self.state.show_linedefs
            && let Some(ld) = self
                .state
                .hovered_linedef
                .and_then(|id| self.data.linedefs.get(id))
        {
            let line = Path::new(|path| segment(path, screen(ld.v1), screen(ld.v2)));
            frame.stroke(&line, stroke(3., selected));
        }

        if self.state.show_vertices
            && let Some(vx) = self
                .state
                .hovered_vertex
                .and_then(|id| self.data.vertices.get(id))
        {
            let at = screen(vx.pos);
            frame.fill(
                &Path::new(|path| circle(path, at, 5.)),
                CanvasColors::color([255, 220, 50, 255]),
            );
            frame.stroke(
                &Path::new(|path| circle(path, at, 7.)),
                stroke(1.5, CanvasColors::color([255, 220, 50, 120])),
            );
        }

        if self.state.show_divlines
            && let Some(divlines) = self
                .state
                .selected_subsector
                .and_then(|sel| self.data.ss_divline_path.get(sel))
        {
            let center = self.screen_to_map(vc, vc);
            let reach = vc.length() / self.state.zoom;
            for (depth, &dl_idx) in divlines.iter().enumerate() {
                let dl = &self.data.divlines[dl_idx];
                let len = dl.dir.length();
                if len < 1e-6 {
                    continue;
                }
                let dir = dl.dir / len;
                // Only spans the view: far endpoints at high zoom exceed f32 precision in lyon.
                let extent = dl.origin.distance(center) + reach;
                let (p1, p2) = (
                    screen(dl.origin - dir * extent),
                    screen(dl.origin + dir * extent),
                );
                let alpha = (200 - (depth as u32 * 8).min(160)) as u8;
                frame.stroke(
                    &Path::new(|path| segment(path, p1, p2)),
                    stroke(1., CanvasColors::color([0, 200, 255, alpha])),
                );
            }
        }

        self.draw_drag(frame, vc);
    }

    fn draw_drag(&self, frame: &mut Frame, vc: Vec2) {
        let Some(cursor) = self.pointer else { return };
        match self.state.drag_tool {
            DragTool::LineProbe {
                start,
            } => {
                let from = self.map_to_screen(start, vc);
                frame.stroke(
                    &Path::new(|path| segment(path, from, cursor)),
                    stroke(2., CanvasColors::color([255, 100, 0, 200])),
                );
            }
            DragTool::RectSelect {
                start,
            } => {
                let from = self.map_to_screen(start, vc);
                let (min, max) = (from.min(cursor), from.max(cursor));
                let rect = Path::new(|path| {
                    polygon(
                        path,
                        [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)].into_iter(),
                    );
                });
                frame.fill(&rect, CanvasColors::color([255, 200, 0, 20]));
                frame.stroke(&rect, stroke(2., CanvasColors::color([255, 200, 0, 200])));
            }
            DragTool::None => {}
        }
    }
}
