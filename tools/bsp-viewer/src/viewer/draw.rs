//! 2D map layers on an Iced canvas: cached map geometry under a hover and selection overlay, built only for what the viewport shows.

use glam::Vec2;
use iced::widget::canvas::path::Builder;
use iced::widget::canvas::{Frame, Geometry, Path, Program, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use ui_common::appearance::CanvasColors;

use super::data::ViewSubsector;
use super::query::DragTool;
use super::{Layer, MapViewerApp};

/// Screen pixels the culling rectangle grows by, so strokes and markers across the edge still draw.
const CULL_MARGIN_PX: f32 = 8.;

/// A stable fire-palette colour per subsector, so neighbours read apart.
fn flame_color(index: usize, alpha: u8) -> Color {
    let mut h = u32::try_from(index)
        .expect("subsector counts fit u32")
        .wrapping_mul(0x9E37_79B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    let hue = h % 60;
    let channel = |value: u32| u8::try_from(value).expect("flame channels stay within a byte");
    let (r, g, b) = if hue < 20 {
        (255, channel(hue * 9), 0)
    } else if hue < 40 {
        (255, channel(180 + (hue - 20) * 75 / 20), 0)
    } else {
        (255, 255, channel((hue - 40) * 6))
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
        vec![
            self.map
                .draw(renderer, bounds.size(), |frame| self.draw_map(frame)),
            self.overlay
                .draw(renderer, bounds.size(), |frame| self.draw_overlay(frame)),
        ]
    }
}

impl MapViewerApp {
    fn outline(&self, path: &mut Builder, ss: &ViewSubsector) {
        polygon(path, ss.vertices.iter().map(|&at| self.map_to_screen(at)));
    }

    fn aabb(&self, path: &mut Builder, ss: &ViewSubsector) {
        let (min, max) = (ss.aabb_min, ss.aabb_max);
        polygon(
            path,
            [Vec2::new(min.x, max.y), max, Vec2::new(max.x, min.y), min]
                .into_iter()
                .map(|at| self.map_to_screen(at)),
        );
    }

    fn draw_map(&self, frame: &mut Frame) {
        frame.fill_rectangle(
            Point::ORIGIN,
            frame.size(),
            CanvasColors::color(self.style.back),
        );
        let (min, max) = self.visible_rect(CULL_MARGIN_PX);
        let mut slots = Vec::new();
        self.subsectors_index.within(min, max, &mut slots);
        let polygons: Vec<&ViewSubsector> = slots
            .iter()
            .map(|&slot| &self.data.subsectors[slot])
            .filter(|ss| ss.vertices.len() >= 3)
            .collect();

        if self.layer_enabled(Layer::Sectors) {
            self.fill_sectors(frame, &polygons);
        }
        if self.layer_enabled(Layer::Fill) {
            for ss in &polygons {
                let fill = Path::new(|path| self.outline(path, ss));
                frame.fill(&fill, flame_color(ss.index, 160));
            }
        }
        if self.layer_enabled(Layer::Polygons) {
            self.stroke_polygon_edges(frame, &polygons);
        }
        if self.layer_enabled(Layer::Aabbs) {
            let boxes = Path::new(|path| {
                for ss in &polygons {
                    self.aabb(path, ss);
                }
            });
            frame.stroke(
                &boxes,
                stroke(0.5, CanvasColors::color([255, 100, 255, 60])),
            );
        }
        if self.layer_enabled(Layer::Linedefs) {
            self.lines_index.within(min, max, &mut slots);
            self.stroke_linedefs(frame, &slots);
        }
        if self.layer_enabled(Layer::Segments) {
            self.segments_index.within(min, max, &mut slots);
            self.stroke_segments(frame, &slots);
        }
        if self.layer_enabled(Layer::Vertices) {
            self.vertices_index.within(min, max, &mut slots);
            let dots = Path::new(|path| {
                for &slot in &slots {
                    circle(path, self.map_to_screen(self.data.vertices[slot].pos), 2.5);
                }
            });
            frame.fill(&dots, CanvasColors::color([180, 180, 255, 200]));
        }
    }

    /// One fill per sector over all its visible subsectors, shaded by floor flat and height.
    fn fill_sectors(&self, frame: &mut Frame, polygons: &[&ViewSubsector]) {
        let mut by_sector = polygons.to_vec();
        by_sector.sort_by_key(|ss| ss.sector_id);
        for run in by_sector.chunk_by(|a, b| a.sector_id == b.sector_id) {
            let fill = Path::new(|path| {
                for ss in run {
                    self.outline(path, ss);
                }
            });
            frame.fill(&fill, self.data.sector_fill[run[0].sector_id]);
        }
    }

    fn stroke_polygon_edges(&self, frame: &mut Frame, polygons: &[&ViewSubsector]) {
        let edges = Path::new(|path| {
            for ss in polygons {
                let n = ss.vertices.len();
                for i in 0..n {
                    segment(
                        path,
                        self.map_to_screen(ss.vertices[i]),
                        self.map_to_screen(ss.vertices[(i + 1) % n]),
                    );
                }
            }
        });
        let mut edge = self.style.special;
        edge[3] = 200;
        frame.stroke(&edges, stroke(1., CanvasColors::color(edge)));
        if self.layer_enabled(Layer::Vertices) {
            let corners = Path::new(|path| {
                for &at in polygons.iter().flat_map(|ss| &ss.vertices) {
                    circle(path, self.map_to_screen(at), 2.5);
                }
            });
            frame.fill(&corners, CanvasColors::color(self.style.special));
        }
    }

    fn stroke_linedefs(&self, frame: &mut Frame, slots: &[usize]) {
        for (two_sided, width, color) in [
            (true, 1.2, self.style.two_sided),
            (false, 1.5, self.style.one_sided),
        ] {
            let lines = Path::new(|path| {
                for &slot in slots {
                    let ld = &self.data.linedefs[slot];
                    if ld.is_two_sided == two_sided {
                        segment(path, self.map_to_screen(ld.v1), self.map_to_screen(ld.v2));
                    }
                }
            });
            frame.stroke(&lines, stroke(width, CanvasColors::color(color)));
        }
    }

    fn stroke_segments(&self, frame: &mut Frame, slots: &[usize]) {
        for (two_sided, color) in [(true, [80, 200, 255, 255]), (false, [120, 255, 120, 255])] {
            let segs = Path::new(|path| {
                for &slot in slots {
                    let seg = &self.data.segments[slot];
                    if seg.back_sector_id.is_some() != two_sided {
                        continue;
                    }
                    // Inset toward the front side so a two-sided line's segs read as two lines.
                    let dir = (seg.v2 - seg.v1).normalize_or_zero();
                    let inset = Vec2::new(-dir.y, dir.x) * 2.0;
                    let p1 = self.map_to_screen(seg.v1 + inset);
                    let p2 = self.map_to_screen(seg.v2 + inset);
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

    fn draw_overlay(&self, frame: &mut Frame) {
        let screen = |at: Vec2| self.map_to_screen(at);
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

        if self.layer_enabled(Layer::Aabbs)
            && let Some(ss) = self
                .state
                .selected_subsector
                .and_then(|id| self.data.subsectors.get(id))
            && ss.vertices.len() >= 3
        {
            frame.stroke(
                &Path::new(|path| self.aabb(path, ss)),
                stroke(2.5, CanvasColors::color([255, 255, 0, 255])),
            );
        }

        if self.layer_enabled(Layer::Linedefs)
            && let Some(ld) = self
                .state
                .hovered_linedef
                .and_then(|id| self.data.linedefs.get(id))
        {
            let line = Path::new(|path| segment(path, screen(ld.v1), screen(ld.v2)));
            frame.stroke(&line, stroke(3., selected));
        }

        if self.layer_enabled(Layer::Vertices)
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

        if self.layer_enabled(Layer::Divlines) {
            self.stroke_divlines(frame);
        }

        self.draw_drag(frame);
    }

    /// The selected subsector's partition lines, root first, fading with BSP depth.
    fn stroke_divlines(&self, frame: &mut Frame) {
        let Some(divlines) = self
            .state
            .selected_subsector
            .and_then(|sel| self.data.ss_divline_path.get(sel))
        else {
            return;
        };
        let half = self.viewport * 0.5;
        let center = self.screen_to_map(half);
        let reach = half.length() / self.state.zoom;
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
                self.map_to_screen(dl.origin - dir * extent),
                self.map_to_screen(dl.origin + dir * extent),
            );
            let fade = u8::try_from(depth.saturating_mul(8).min(160)).expect("fade is at most 160");
            frame.stroke(
                &Path::new(|path| segment(path, p1, p2)),
                stroke(1., CanvasColors::color([0, 200, 255, 200 - fade])),
            );
        }
    }

    fn draw_drag(&self, frame: &mut Frame) {
        let Some(cursor) = self.pointer else { return };
        match self.state.drag_tool {
            DragTool::LineProbe {
                start,
            } => {
                let from = self.map_to_screen(start);
                frame.stroke(
                    &Path::new(|path| segment(path, from, cursor)),
                    stroke(2., CanvasColors::color([255, 100, 0, 200])),
                );
            }
            DragTool::RectSelect {
                start,
            } => {
                let from = self.map_to_screen(start);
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
