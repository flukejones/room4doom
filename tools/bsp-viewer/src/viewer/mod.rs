mod draw;
mod geom;
mod query;
mod spatial;

pub mod data;

pub use data::{ViewerData, extract_viewer_data};

use std::fmt::Write as _;
use std::mem;

use geom::{point_in_polygon, point_to_segment_dist};
use glam::Vec2;
use iced::keyboard::Modifiers;
use iced::mouse::ScrollDelta;
use iced::widget::canvas::Cache;
use query::DragTool;
use ui_common::appearance::CanvasColors;

/// Pointer travel before a press becomes a drag, in logical pixels.
const DRAG_SLOP: f32 = 3.;
/// Logical pixels one wheel line scrolls.
const LINE_WHEEL_PX: f32 = 40.;
/// Zoom factor per scrolled logical pixel.
const ZOOM_PER_PX: f32 = 1.002;
/// Pixels per map unit, clamped.
const MIN_ZOOM: f32 = 0.01;
const MAX_ZOOM: f32 = 200.;
/// Smallest per-event pinch factor; a larger inward pinch would invert the zoom.
#[cfg(target_os = "macos")]
const PINCH_MIN: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Primary,
    Middle,
}

/// What must be redrawn; ordered so `max` merges two changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Damage {
    Clean,
    /// Hover, selection and drag marks over an unchanged map.
    Overlay,
    /// The map layers.
    Map,
}

/// What a press does once it travels past the slop, chosen from its button and modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    /// Middle or Alt-drag moves the view.
    Pan,
    /// A plain drag queries a rectangle; a click pins a subsector.
    Select,
    /// A Cmd/Ctrl-drag probes a line; a click queries the sector.
    Probe,
}

#[derive(Clone, Copy)]
struct Drag {
    gesture: Gesture,
    button: MouseButton,
    start: Vec2,
    last: Vec2,
    moved: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Layer {
    Linedefs,
    Segments,
    Sectors,
    Aabbs,
    Divlines,
    Polygons,
    Fill,
    Vertices,
}
impl Layer {
    pub const ALL: [Self; 8] = [
        Self::Linedefs,
        Self::Segments,
        Self::Sectors,
        Self::Aabbs,
        Self::Divlines,
        Self::Polygons,
        Self::Fill,
        Self::Vertices,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Linedefs => "Linedefs",
            Self::Segments => "Segments",
            Self::Sectors => "Sector colours",
            Self::Aabbs => "Subsector AABBs",
            Self::Divlines => "Divlines (hover)",
            Self::Polygons => "Polygons",
            Self::Fill => "Polygon fill",
            Self::Vertices => "Vertices",
        }
    }
    fn flag(self, state: &mut ViewState) -> &mut bool {
        match self {
            Self::Linedefs => &mut state.show_linedefs,
            Self::Segments => &mut state.show_segments,
            Self::Sectors => &mut state.show_sectors,
            Self::Aabbs => &mut state.show_aabb,
            Self::Divlines => &mut state.show_divlines,
            Self::Polygons => &mut state.show_map_polygon_edges,
            Self::Fill => &mut state.show_polygon_fill,
            Self::Vertices => &mut state.show_vertices,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Layer(Layer),
    Unpin,
    Fit,
}

struct ViewState {
    offset: Vec2,
    zoom: f32,
    show_linedefs: bool,
    show_segments: bool,
    show_sectors: bool,
    show_aabb: bool,
    show_divlines: bool,
    show_map_polygon_edges: bool,
    show_polygon_fill: bool,
    show_vertices: bool,
    selected_subsector: Option<usize>,
    hovered_linedef: Option<usize>,
    hovered_subsector: Option<usize>,
    hovered_vertex: Option<usize>,
    hovered_polygon_edge: Option<(usize, usize)>,
    pinned: bool,
    drag_tool: DragTool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            offset: Vec2::ZERO,
            zoom: 1.0,
            show_linedefs: true,
            show_segments: false,
            show_sectors: false,
            show_aabb: false,
            show_divlines: false,
            show_map_polygon_edges: true,
            show_polygon_fill: false,
            show_vertices: false,
            selected_subsector: None,
            hovered_linedef: None,
            hovered_subsector: None,
            hovered_vertex: None,
            hovered_polygon_edge: None,
            pinned: false,
            drag_tool: DragTool::None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct HoverKey {
    line: Option<usize>,
    subsector: Option<usize>,
    vertex: Option<usize>,
    edge: Option<(usize, usize)>,
}

/// Map state, interactions, diagnostics, and rendering shared by every UI.
pub struct MapViewerApp {
    pub data: ViewerData,
    state: ViewState,
    map_center: Vec2,
    pointer: Option<Vec2>,
    drag: Option<Drag>,
    // Logical size, like every pointer, zoom and pan value.
    viewport: Vec2,
    map: Cache,
    overlay: Cache,
    lines_index: spatial::SpatialIndex,
    segments_index: spatial::SpatialIndex,
    vertices_index: spatial::SpatialIndex,
    subsectors_index: spatial::SpatialIndex,
    candidates: Vec<usize>,
    fitted: bool,
    damage: Damage,
    style: CanvasColors,
}

impl MapViewerApp {
    pub fn new(data: ViewerData) -> Self {
        let map_center = (data.min + data.max) * 0.5;
        let segment = |a: Vec2, b: Vec2| (a.min(b), a.max(b));
        let lines_index =
            spatial::SpatialIndex::new(data.linedefs.iter().map(|line| segment(line.v1, line.v2)));
        let segments_index =
            spatial::SpatialIndex::new(data.segments.iter().map(|seg| segment(seg.v1, seg.v2)));
        let vertices_index =
            spatial::SpatialIndex::new(data.vertices.iter().map(|vertex| (vertex.pos, vertex.pos)));
        let subsectors_index =
            spatial::SpatialIndex::new(data.subsectors.iter().map(|ss| (ss.aabb_min, ss.aabb_max)));
        Self {
            lines_index,
            segments_index,
            vertices_index,
            subsectors_index,
            candidates: Vec::new(),
            map: Cache::new(),
            overlay: Cache::new(),
            data,
            state: ViewState::default(),
            map_center,
            pointer: None,
            drag: None,
            viewport: Vec2::ZERO,
            fitted: false,
            damage: Damage::Map,
            style: CanvasColors::PRINT,
        }
    }
    fn mark(&mut self, damage: Damage) {
        self.damage = self.damage.max(damage);
    }
    pub fn set_style(&mut self, style: CanvasColors) {
        if self.style != style {
            self.style = style;
            self.mark(Damage::Map);
        }
    }
    pub fn pinned(&self) -> bool {
        self.state.pinned
    }
    pub fn interacting(&self) -> bool {
        self.drag.is_some()
    }
    /// A pan holds the pointer.
    pub fn grabbing(&self) -> bool {
        self.drag.is_some_and(|drag| drag.gesture == Gesture::Pan)
    }
    pub fn layer_enabled(&self, layer: Layer) -> bool {
        match layer {
            Layer::Linedefs => self.state.show_linedefs,
            Layer::Segments => self.state.show_segments,
            Layer::Sectors => self.state.show_sectors,
            Layer::Aabbs => self.state.show_aabb,
            Layer::Divlines => self.state.show_divlines,
            Layer::Polygons => self.state.show_map_polygon_edges,
            Layer::Fill => self.state.show_polygon_fill,
            Layer::Vertices => self.state.show_vertices,
        }
    }
    pub fn control(&mut self, control: Control) {
        match control {
            Control::Layer(layer) => {
                let flag = layer.flag(&mut self.state);
                *flag = !*flag;
            }
            Control::Unpin => self.state.pinned = false,
            Control::Fit => {
                self.state.offset = Vec2::ZERO;
                self.fit_zoom(self.viewport);
            }
        }
        self.update_hover();
        self.mark(Damage::Map);
    }
    pub fn release_input(&mut self) {
        if self.drag.take().is_some() {
            self.mark(Damage::Overlay);
        }
        self.state.drag_tool = DragTool::None;
    }
    /// Start a press at `pos`; its gesture is fixed now from `button` and the held `modifiers`.
    pub fn pointer_down(&mut self, button: MouseButton, pos: Vec2, modifiers: Modifiers) {
        self.pointer = Some(pos);
        self.update_hover();
        let gesture = match button {
            MouseButton::Middle => Gesture::Pan,
            MouseButton::Primary if modifiers.alt() => Gesture::Pan,
            MouseButton::Primary if modifiers.logo() || modifiers.control() => Gesture::Probe,
            MouseButton::Primary => Gesture::Select,
        };
        self.drag = Some(Drag {
            gesture,
            button,
            start: pos,
            last: pos,
            moved: false,
        });
        self.mark(Damage::Overlay);
    }
    pub fn pointer_move(&mut self, pos: Option<Vec2>) {
        if pos == self.pointer && self.drag.is_none() {
            return;
        }
        let before = (self.hover_key(), self.selection_key());
        self.pointer = pos;
        if let Some(pos) = pos
            && let Some(mut drag) = self.drag
        {
            let delta = pos - drag.last;
            drag.moved |= pos.distance(drag.start) > DRAG_SLOP;
            if drag.moved && delta != Vec2::ZERO {
                let start = self.screen_to_map(drag.start);
                match drag.gesture {
                    Gesture::Pan => self.pan(delta),
                    Gesture::Select => {
                        self.state.drag_tool = DragTool::RectSelect {
                            start,
                        };
                        self.mark(Damage::Overlay);
                    }
                    Gesture::Probe => {
                        self.state.drag_tool = DragTool::LineProbe {
                            start,
                        };
                        self.mark(Damage::Overlay);
                    }
                }
            }
            drag.last = pos;
            self.drag = Some(drag);
        }
        self.update_hover();
        if before != (self.hover_key(), self.selection_key()) {
            self.mark(Damage::Overlay);
        }
    }
    /// Returns clipboard text when a click or completed drag produces a query.
    pub fn pointer_up(&mut self, button: MouseButton, pos: Vec2) -> Option<String> {
        let drag = self.drag.take()?;
        if drag.button != button {
            self.drag = Some(drag);
            return None;
        }
        let tool = mem::replace(&mut self.state.drag_tool, DragTool::None);
        self.mark(Damage::Overlay);
        let end = self.screen_to_map(pos);
        let query = match tool {
            DragTool::LineProbe {
                start,
            } if end.distance(start) > 1.0 => Some(self.query_line(start, end)),
            DragTool::RectSelect {
                start,
            } if (end.x - start.x).abs() > 1.0 && (end.y - start.y).abs() > 1.0 => {
                Some(self.query_rect(start.min(end), start.max(end)))
            }
            _ => None,
        };
        if let Some(text) = query {
            return Some(self.output_query(&text));
        }
        if drag.moved {
            return None;
        }
        match drag.gesture {
            Gesture::Probe => {
                let ss = self
                    .state
                    .hovered_subsector
                    .and_then(|id| self.data.subsectors.get(id))?;
                return Some(self.output_query(&self.query_sector(ss.sector_id)));
            }
            Gesture::Select => {
                if let Some(id) = self.state.hovered_subsector {
                    if self.state.pinned && self.state.selected_subsector == Some(id) {
                        self.state.pinned = false;
                    } else {
                        self.state.selected_subsector = Some(id);
                        self.state.pinned = true;
                    }
                }
            }
            Gesture::Pan => {}
        }
        None
    }
    /// Trackpad scrolls pan; wheel lines and Ctrl-scrolls zoom about the cursor.
    pub fn scroll(&mut self, pos: Vec2, delta: ScrollDelta, modifiers: Modifiers) {
        match delta {
            ScrollDelta::Pixels {
                x,
                y,
            } if !modifiers.control() => self.pan(Vec2::new(x, y)),
            ScrollDelta::Pixels {
                y,
                ..
            } => self.zoom_at(pos, ZOOM_PER_PX.powf(y)),
            ScrollDelta::Lines {
                y,
                ..
            } => self.zoom_at(pos, ZOOM_PER_PX.powf(y * LINE_WHEEL_PX)),
        }
    }
    /// Zoom by one pinch step about the pointer, or the view centre when it is outside.
    #[cfg(target_os = "macos")]
    pub fn pinch(&mut self, delta: f32) {
        let at = self.pointer.unwrap_or(self.viewport * 0.5);
        self.zoom_at(at, (1. + delta).max(PINCH_MIN));
    }
    fn pan(&mut self, delta: Vec2) {
        self.state.offset += delta;
        self.update_hover();
        self.mark(Damage::Map);
    }
    fn zoom_at(&mut self, pos: Vec2, factor: f32) {
        let anchor = self.screen_to_map(pos);
        self.state.zoom = (self.state.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.state.offset += pos - self.map_to_screen(anchor);
        self.update_hover();
        self.mark(Damage::Map);
    }
    /// Clears the canvas caches a change since the last frame touched.
    pub fn redraw(&mut self, viewport: Vec2) {
        let viewport = viewport.max(Vec2::ONE);
        if viewport != self.viewport {
            self.viewport = viewport;
            self.update_hover();
            self.mark(Damage::Map);
        }
        if !self.fitted {
            self.fit_zoom(viewport);
            self.update_hover();
            self.fitted = true;
        }
        match mem::replace(&mut self.damage, Damage::Clean) {
            Damage::Clean => {}
            Damage::Overlay => self.overlay.clear(),
            Damage::Map => {
                self.overlay.clear();
                self.map.clear();
            }
        }
    }
    pub fn summary(&self) -> String {
        format!(
            "Sectors: {}\nLinedefs: {}\nSubsectors: {}",
            self.data.sectors.len(),
            self.data.linedefs.len(),
            self.data.subsectors.len()
        )
    }
    pub fn selection_key(&self) -> Option<usize> {
        self.state.selected_subsector
    }
    pub fn hover_key(&self) -> HoverKey {
        HoverKey {
            line: self.state.hovered_linedef,
            subsector: self.state.hovered_subsector,
            vertex: self.state.hovered_vertex,
            edge: self.state.hovered_polygon_edge,
        }
    }
    pub fn selection_info(&self) -> String {
        let Some(id) = self.state.selected_subsector else {
            return "Hover a subsector to select".into();
        };
        let mut info = String::new();
        self.write_subsector_info(id, "\n", &mut info);
        info
    }
    fn write_subsector_info(&self, id: usize, separator: &str, info: &mut String) {
        let ss = &self.data.subsectors[id];
        let sector = &self.data.sectors[ss.sector_id];
        let _ = write!(
            info,
            "Subsector: {}{separator}Sector: {}{separator}Floor: {}{separator}Ceil: {}{separator}Light: {}{separator}Special: {}{separator}Tag: {}",
            ss.index,
            ss.sector_id,
            sector.floor_height,
            sector.ceiling_height,
            sector.light_level,
            sector.special,
            sector.tag
        );
    }
    pub fn hover_info(&self) -> String {
        let mut info = String::new();
        if let Some(id) = self.state.hovered_subsector {
            self.write_subsector_info(id, "  ", &mut info);
            info.push('\n');
        }
        if let Some((ss, edge)) = self
            .state
            .hovered_polygon_edge
            .and_then(|(id, edge)| self.data.subsectors.get(id).map(|ss| (ss, edge)))
        {
            let a = ss.vertices[edge];
            let b = ss.vertices[(edge + 1) % ss.vertices.len()];
            let _ = writeln!(
                info,
                "Edge: ss{} e{}/{}  from ({:.1},{:.1}) to ({:.1},{:.1})  len {:.2}",
                ss.index,
                edge,
                ss.vertices.len(),
                a.x,
                a.y,
                b.x,
                b.y,
                a.distance(b)
            );
        }
        if let Some(line) = self
            .state
            .hovered_linedef
            .and_then(|id| self.data.linedefs.get(id))
        {
            let _ = writeln!(
                info,
                "LD: {}  front: {}  back: {:?}  sided: {}  special: {}  tag: {}",
                line.index,
                line.front_sector_id,
                line.back_sector_id,
                if line.is_two_sided { 2 } else { 1 },
                line.special,
                line.tag
            );
        }
        if let Some(vertex) = self
            .state
            .hovered_vertex
            .and_then(|id| self.data.vertices.get(id))
        {
            let _ = writeln!(
                info,
                "VX: {}  pos: ({:.1},{:.1})  linedefs: {:?}",
                vertex.index, vertex.pos.x, vertex.pos.y, vertex.linedef_ids
            );
        }
        info
    }
    /// Map point to canvas-local logical pixels; the map centre sits mid-viewport before panning.
    fn map_to_screen(&self, pos: Vec2) -> Vec2 {
        let relative = (pos - self.map_center) * self.state.zoom;
        self.viewport * 0.5 + Vec2::new(relative.x, -relative.y) + self.state.offset
    }
    fn screen_to_map(&self, pos: Vec2) -> Vec2 {
        let relative = (pos - self.viewport * 0.5 - self.state.offset) / self.state.zoom;
        self.map_center + Vec2::new(relative.x, -relative.y)
    }
    /// The map rectangle the viewport shows, grown by `margin_px` screen pixels.
    fn visible_rect(&self, margin_px: f32) -> (Vec2, Vec2) {
        let a = self.screen_to_map(Vec2::ZERO);
        let b = self.screen_to_map(self.viewport);
        let margin = Vec2::splat(margin_px / self.state.zoom);
        (a.min(b) - margin, a.max(b) + margin)
    }
    fn fit_zoom(&mut self, size: Vec2) {
        let extent = self.data.max - self.data.min;
        if extent.min_element() > 0.0 {
            self.state.zoom = (size / extent).min_element() * 0.9;
        }
        self.mark(Damage::Map);
    }
    /// Re-pick what lies under the pointer; the selection follows it unless pinned.
    fn update_hover(&mut self) {
        self.state.hovered_linedef = None;
        self.state.hovered_subsector = None;
        self.state.hovered_vertex = None;
        self.state.hovered_polygon_edge = None;

        let Some(pointer) = self.pointer else {
            return;
        };
        let mouse_map = self.screen_to_map(pointer);

        let threshold = 5.0 / self.state.zoom;
        let mut best_dist = threshold;
        self.lines_index
            .around(mouse_map, threshold, &mut self.candidates);
        for &slot in &self.candidates {
            let ld = &self.data.linedefs[slot];
            let dist = point_to_segment_dist(mouse_map, ld.v1, ld.v2);
            if dist < best_dist {
                best_dist = dist;
                self.state.hovered_linedef = Some(ld.index);
            }
        }

        if self.state.show_vertices {
            let vx_threshold = 6.0 / self.state.zoom;
            let mut best_vx_dist = vx_threshold;
            self.vertices_index
                .around(mouse_map, vx_threshold, &mut self.candidates);
            for &slot in &self.candidates {
                let vx = &self.data.vertices[slot];
                let dist = (mouse_map - vx.pos).length();
                if dist < best_vx_dist {
                    best_vx_dist = dist;
                    self.state.hovered_vertex = Some(vx.index);
                }
            }
        }

        self.subsectors_index
            .around(mouse_map, 0.0, &mut self.candidates);
        for &slot in &self.candidates {
            let ss = &self.data.subsectors[slot];
            if ss.vertices.len() >= 3 && point_in_polygon(mouse_map, &ss.vertices) {
                self.state.hovered_subsector = Some(ss.index);
                break;
            }
        }

        if self.state.show_map_polygon_edges || self.state.show_polygon_fill {
            let edge_threshold = 4.0 / self.state.zoom;
            let mut best_edge_dist = edge_threshold;
            self.subsectors_index
                .around(mouse_map, edge_threshold, &mut self.candidates);
            for &slot in &self.candidates {
                let ss = &self.data.subsectors[slot];
                let n = ss.vertices.len();
                for i in 0..n {
                    let dist =
                        point_to_segment_dist(mouse_map, ss.vertices[i], ss.vertices[(i + 1) % n]);
                    if dist < best_edge_dist {
                        best_edge_dist = dist;
                        self.state.hovered_polygon_edge = Some((ss.index, i));
                    }
                }
            }
        }

        if !self.state.pinned {
            self.state.selected_subsector = self.state.hovered_subsector;
        }
    }
}

#[cfg(test)]
mod tests {
    use test_utils::{doom1_wad_path, load_map};
    use wad::WadData;

    use super::*;

    const VIEWPORT: Vec2 = Vec2::new(640., 480.);

    fn e1m1() -> MapViewerApp {
        let wad = WadData::new(&doom1_wad_path());
        let level = load_map(&doom1_wad_path(), "E1M1");
        MapViewerApp::new(extract_viewer_data("E1M1", &level, &wad))
    }

    #[test]
    fn indexed_hover_and_culling_match_exhaustive_geometry_and_redraws_follow_damage() {
        let mut app = e1m1();
        app.control(Control::Layer(Layer::Vertices));
        app.redraw(VIEWPORT);
        for zoom in [0.05, 1., 8.] {
            app.state.zoom = zoom;
            let (min, max) = app.visible_rect(0.);
            let mut visible = Vec::new();
            app.subsectors_index.within(min, max, &mut visible);
            let overlapping: Vec<_> = app
                .data
                .subsectors
                .iter()
                .enumerate()
                .filter(|(_, ss)| ss.aabb_min.cmple(max).all() && ss.aabb_max.cmpge(min).all())
                .map(|(slot, _)| slot)
                .collect();
            assert_eq!(visible, overlapping, "zoom {zoom}");
            for y in (0_u16..480).step_by(17) {
                for x in (0_u16..640).step_by(19) {
                    let cursor = Vec2::new(f32::from(x), f32::from(y));
                    let point = app.screen_to_map(cursor);
                    let nearest = |items: &[(usize, f32)], radius: f32| {
                        items
                            .iter()
                            .fold((None, radius), |best, &(id, distance)| {
                                if distance < best.1 {
                                    (Some(id), distance)
                                } else {
                                    best
                                }
                            })
                            .0
                    };
                    let lines: Vec<_> = app
                        .data
                        .linedefs
                        .iter()
                        .map(|line| (line.index, point_to_segment_dist(point, line.v1, line.v2)))
                        .collect();
                    let vertices: Vec<_> = app
                        .data
                        .vertices
                        .iter()
                        .map(|vertex| (vertex.index, vertex.pos.distance(point)))
                        .collect();
                    let subsector = app
                        .data
                        .subsectors
                        .iter()
                        .find(|ss| ss.vertices.len() >= 3 && point_in_polygon(point, &ss.vertices))
                        .map(|ss| ss.index);
                    let mut edge = None;
                    let mut distance = 4. / zoom;
                    for ss in &app.data.subsectors {
                        for (i, &a) in ss.vertices.iter().enumerate() {
                            let d = point_to_segment_dist(
                                point,
                                a,
                                ss.vertices[(i + 1) % ss.vertices.len()],
                            );
                            if d < distance {
                                distance = d;
                                edge = Some((ss.index, i));
                            }
                        }
                    }
                    app.pointer_move(Some(cursor));
                    assert_eq!(app.state.hovered_linedef, nearest(&lines, 5. / zoom));
                    assert_eq!(app.state.hovered_vertex, nearest(&vertices, 6. / zoom));
                    assert_eq!(app.state.hovered_subsector, subsector);
                    assert_eq!(app.state.hovered_polygon_edge, edge);
                }
            }
        }
        app.pointer_move(None);
        app.pointer_move(Some(Vec2::splat(-1_000_000.)));
        app.redraw(VIEWPORT);
        app.pointer_move(Some(Vec2::splat(-999_999.)));
        assert_eq!(
            app.damage,
            Damage::Clean,
            "moving over empty space keeps both layers"
        );
        let line = &app.data.linedefs[0];
        let midpoint = app.map_to_screen((line.v1 + line.v2) * 0.5);
        app.pointer_move(Some(midpoint));
        assert_eq!(
            app.damage,
            Damage::Overlay,
            "hovering a line keeps the map layer"
        );
        app.redraw(VIEWPORT);
        app.control(Control::Layer(Layer::Fill));
        assert_eq!(app.damage, Damage::Map, "a layer toggle redraws the map");
        app.redraw(VIEWPORT);
        assert_eq!(app.damage, Damage::Clean);
    }

    #[test]
    fn pointer_gestures_follow_the_editor_bindings() {
        let mut app = e1m1();
        app.redraw(VIEWPORT);
        let cursor = Vec2::new(200., 150.);
        let under = |app: &MapViewerApp| app.screen_to_map(cursor);

        let before = under(&app);
        app.scroll(
            cursor,
            ScrollDelta::Pixels {
                x: 30.,
                y: -20.,
            },
            Modifiers::empty(),
        );
        assert!(
            app.map_to_screen(before)
                .distance(cursor + Vec2::new(30., -20.))
                < 1e-3,
            "a trackpad scroll carries the map with it"
        );

        let zoom = app.state.zoom;
        let anchor = under(&app);
        app.scroll(
            cursor,
            ScrollDelta::Lines {
                x: 0.,
                y: 2.,
            },
            Modifiers::empty(),
        );
        assert!(app.state.zoom > zoom, "wheel up zooms in");
        assert!(
            under(&app).distance(anchor) < 1e-3,
            "the map point under the cursor stays put"
        );
        let zoom = app.state.zoom;
        app.scroll(
            cursor,
            ScrollDelta::Pixels {
                x: 0.,
                y: -50.,
            },
            Modifiers::CTRL,
        );
        assert!(app.state.zoom < zoom, "a ctrl-scroll down zooms out");

        for (button, modifiers) in [
            (MouseButton::Middle, Modifiers::empty()),
            (MouseButton::Primary, Modifiers::ALT),
        ] {
            let grabbed = under(&app);
            app.pointer_down(button, cursor, modifiers);
            app.pointer_move(Some(cursor + Vec2::new(40., 25.)));
            assert!(app.grabbing());
            assert_eq!(app.pointer_up(button, cursor + Vec2::new(40., 25.)), None);
            assert!(
                app.map_to_screen(grabbed)
                    .distance(cursor + Vec2::new(40., 25.))
                    < 1e-3,
                "{button:?} drag pans"
            );
        }

        for (modifiers, header) in [
            (Modifiers::empty(), "--- RECT_SELECT ---"),
            (Modifiers::COMMAND, "--- LINE_PROBE ---"),
        ] {
            let offset = app.state.offset;
            app.pointer_down(MouseButton::Primary, cursor, modifiers);
            app.pointer_move(Some(cursor + Vec2::new(120., 90.)));
            let query = app
                .pointer_up(MouseButton::Primary, cursor + Vec2::new(120., 90.))
                .expect("a completed drag queries the map");
            assert!(query.contains(header), "{query}");
            assert_eq!(
                app.state.offset, offset,
                "a query drag leaves the view still"
            );
        }
    }
}
