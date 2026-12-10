//! Dialog window size and placement, persisted per kind as an offset from the main window.

use iced::window::{self, Mode, Position};
use iced::{Point, Size, Vector};
use ui_common::window::settings;

#[cfg(target_os = "macos")]
use ui_common::window::attach;

use super::sector::actions as sector_actions;
use super::wall::actions as wall_actions;
use super::{DialogKind, Dialogs, choose_map};
use crate::app::action::Action;
use crate::app::preferences::{PopupWindows, WindowGeom};
use crate::app::session::Session;
use crate::tabs::map_editor::MapTab;

/// Room kept between a dialog and the display edge on each axis.
const DISPLAY_MARGIN: f32 = 48.;

impl DialogKind {
    /// The map list fits its `maps`; every other dialog reopens at its saved size.
    fn opening_size(self, saved: WindowGeom, maps: usize) -> Size {
        let default = match self {
            Self::MapList => return choose_map::window_size(maps),
            Self::Browser => Size::new(840., 520.),
            Self::Remap | Self::Animations => Size::new(520., 520.),
            Self::Prefs => Size::new(640., 640.),
            Self::WallEdit => Size::new(960., 640.),
            Self::SectorEdit => Size::new(840., 640.),
            Self::ProjectSettings => Size::new(600., 520.),
            Self::BuildBsp => Size::new(480., 280.),
            Self::NewMap => Size::new(420., 280.),
            Self::Audit => Size::new(680., 520.),
        };
        if persisted(saved) {
            Size::new(saved.w, saved.h)
        } else {
            default
        }
    }

    pub(crate) fn min_size(self) -> Size {
        match self {
            Self::MapList => choose_map::window_size(1),
            Self::WallEdit => Size::new(640., 360.),
            Self::SectorEdit => Size::new(560., 320.),
            Self::Browser
            | Self::Remap
            | Self::Prefs
            | Self::ProjectSettings
            | Self::BuildBsp
            | Self::NewMap
            | Self::Audit
            | Self::Animations => Size::new(320., 180.),
        }
    }
}

impl Dialogs {
    /// Open the window of the dialog opened as `generation`; a later generation makes the reply stale.
    pub(super) fn place(
        &mut self,
        session: &Session,
        generation: u64,
        main: Option<Point>,
        display: Option<Size>,
    ) -> Action {
        if main.is_some() {
            self.main_position = main;
        }
        let Some(open) = self
            .open
            .as_mut()
            .filter(|open| open.generation == generation && open.window.is_none())
        else {
            return Action::None;
        };
        let saved = session.prefs.popup_windows.get(open.kind);
        let size = open.kind.opening_size(saved, self.drafts.maps.maps.len());
        let (id, opened) = window::open(window_settings(open.kind, size, display));
        open.window = Some(id);
        open.display = display;
        Action::Task(opened.discard())
    }

    /// The main window reports only `Opened` and `Moved`; every other event is the dialog's.
    pub(super) fn track(
        &mut self,
        session: &mut Session,
        map: &MapTab,
        id: window::Id,
        event: &window::Event,
    ) -> Action {
        let ours = self.window() == Some(id);
        match *event {
            window::Event::Opened {
                position,
                size,
                scale_factor,
            } if ours => {
                // Placing reads the saved geometry, so it runs before this open's size is recorded.
                let shown = self.show(session, id, position, size);
                self.record_size(session, size);
                self.rescale(session, map, scale_factor);
                return shown;
            }
            window::Event::Opened {
                position,
                scale_factor,
                ..
            } => {
                self.main_position = position;
                self.ratio = scale_factor;
            }
            window::Event::Moved(at) if ours => self.record_position(session, at),
            // A child dialog moves with the main window, and either window may report first.
            window::Event::Moved(at) => {
                self.main_position = Some(at);
                if let Some(dialog) = self.open.as_ref().and_then(|open| open.position) {
                    self.record_position(session, dialog);
                }
            }
            window::Event::Resized(size) if ours => self.record_size(session, size),
            window::Event::Rescaled(ratio) if ours => self.rescale(session, map, ratio),
            _ => {}
        }
        Action::None
    }

    // The window opened hidden: every path here must show it.
    fn show(
        &mut self,
        session: &mut Session,
        id: window::Id,
        centred: Option<Point>,
        size: Size,
    ) -> Action {
        #[cfg(target_os = "macos")]
        let shown = attach(self.main, id)
            .discard()
            .chain(window::set_mode(id, Mode::Windowed));
        #[cfg(not(target_os = "macos"))]
        let shown = window::set_mode(id, Mode::Windowed);
        let (Some(kind), Some(centred)) = (self.kind(), centred) else {
            return Action::Task(shown);
        };
        let saved = session.prefs.popup_windows.get(kind);
        let display = self.open.as_ref().and_then(|open| open.display);
        let at = match self.main_position {
            Some(main) if persisted(saved) => {
                let wanted = main + Vector::new(saved.off_x, saved.off_y);
                display.map_or(wanted, |display| on_display(wanted, centred, size, display))
            }
            _ => centred,
        };
        self.record_position(session, at);
        Action::Task(window::move_to(id, at).chain(shown))
    }

    fn record_size(&self, session: &mut Session, size: Size) {
        if let Some(kind) = self.kind() {
            store_size(&mut session.prefs.popup_windows, kind, size);
        }
    }

    fn record_position(&mut self, session: &mut Session, at: Point) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        open.position = Some(at);
        if let Some(main) = self.main_position {
            store_offset(&mut session.prefs.popup_windows, open.kind, at - main);
        }
    }

    fn rescale(&mut self, session: &mut Session, map: &MapTab, ratio: f32) {
        if (ratio - self.ratio).abs() <= f32::EPSILON {
            return;
        }
        self.ratio = ratio;
        match self.kind() {
            Some(DialogKind::WallEdit) => {
                wall_actions::rescale(&mut self.drafts.wall, session, &map.editor, ratio);
            }
            Some(DialogKind::SectorEdit) => {
                sector_actions::rescale(&mut self.drafts.sector, session, ratio);
            }
            _ => {}
        }
    }
}

pub(crate) fn clamp_to_display(size: Size, display: Size) -> Size {
    size.min(Size::new(
        display.width - DISPLAY_MARGIN,
        display.height - DISPLAY_MARGIN,
    ))
}

/// A geometry that has recorded a size also recorded where the dialog sat.
fn persisted(geom: WindowGeom) -> bool {
    geom.w > 0. && geom.h > 0.
}

/// Hidden and centred: where centring puts the window reveals its display's origin, which Iced does not report.
fn window_settings(kind: DialogKind, size: Size, display: Option<Size>) -> window::Settings {
    let size = display
        .map_or(size, |display| clamp_to_display(size, display))
        .max(kind.min_size());
    let mut opened = settings(size, Some(kind.min_size()));
    opened.minimizable = false;
    opened.position = Position::Centered;
    opened.visible = false;
    opened
}

/// `wanted`, moved as little as keeps a `size` window on the display that centred it at `centred`.
fn on_display(wanted: Point, centred: Point, size: Size, display: Size) -> Point {
    let spare = Vector::new(display.width - size.width, display.height - size.height);
    let origin = centred - spare * 0.5;
    let x = wanted.x.clamp(origin.x, origin.x + spare.x.max(0.));
    let y = wanted.y.clamp(origin.y, origin.y + spare.y.max(0.));
    Point::new(x, y)
}

fn store_size(windows: &mut PopupWindows, kind: DialogKind, size: Size) {
    let geom = windows.get(kind);
    windows.set(
        kind,
        WindowGeom {
            w: size.width,
            h: size.height,
            ..geom
        },
    );
}

fn store_offset(windows: &mut PopupWindows, kind: DialogKind, offset: Vector) {
    let geom = windows.get(kind);
    windows.set(
        kind,
        WindowGeom {
            off_x: offset.x,
            off_y: offset.y,
            ..geom
        },
    );
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;
    use crate::app::preferences::load_prefs;
    use crate::dialogs::tests::Fixture;
    use crate::dialogs::{DialogRequest, Message};

    #[test]
    fn a_dialog_dragged_along_with_the_main_window_keeps_its_offset() {
        let mut fixture = Fixture::blank();
        let main = fixture.dialogs.main;
        let dialog = fixture.open_beside(DialogRequest::NewMap, Some(Point::new(100., 50.)), None);
        fixture.send(Message::Window(
            dialog,
            window::Event::Moved(Point::new(160., 90.)),
        ));

        // The main window moves 30 right and 20 down, and its child reports the move first.
        fixture.send(Message::Window(
            dialog,
            window::Event::Moved(Point::new(190., 110.)),
        ));
        fixture.send(Message::Window(
            main,
            window::Event::Moved(Point::new(130., 70.)),
        ));

        let saved = fixture.session.prefs.popup_windows.get(DialogKind::NewMap);
        assert_eq!((saved.off_x, saved.off_y), (60., 40.));
    }

    #[test]
    fn closing_a_dialog_saves_where_it_sat() {
        let mut fixture = Fixture::blank();
        let dir = env::temp_dir().join(format!("room4doom-editor-geometry-{}", process::id()));
        let file = dir.join("editor.ron");
        fixture.session.prefs_file = Some(file.clone());
        let dialog = fixture.open_beside(DialogRequest::NewMap, Some(Point::new(100., 50.)), None);

        fixture.send(Message::Window(
            dialog,
            window::Event::Resized(Size::new(500., 300.)),
        ));
        fixture.send(Message::Window(
            dialog,
            window::Event::Moved(Point::new(160., 90.)),
        ));
        fixture.send(Message::Window(dialog, window::Event::CloseRequested));

        let saved = load_prefs(&file).popup_windows.get(DialogKind::NewMap);
        assert_eq!(
            (saved.off_x, saved.off_y, saved.w, saved.h),
            (60., 40., 500., 300.)
        );
        fs::remove_dir_all(&dir).expect("remove the scratch preferences");
    }

    #[test]
    fn a_saved_size_below_the_minimum_opens_at_the_minimum() {
        let tiny = WindowGeom {
            off_x: 0.,
            off_y: 0.,
            w: 100.,
            h: 100.,
        };
        let size = DialogKind::WallEdit.opening_size(tiny, 0);
        let opened = window_settings(DialogKind::WallEdit, size, Some(Size::new(1280., 800.)));
        assert_eq!(
            opened.size,
            Size::new(640., 360.),
            "the wall editor's minimum from the spec table"
        );
    }

    #[test]
    fn a_saved_offset_beyond_the_display_moves_the_dialog_back_onto_it() {
        let mut fixture = Fixture::blank();
        let far = WindowGeom {
            off_x: 5000.,
            off_y: 5000.,
            w: 600.,
            h: 500.,
        };
        fixture
            .session
            .prefs
            .popup_windows
            .set(DialogKind::NewMap, far);
        // A 1280×800 display whose origin is (1920, 0), right of the primary one.
        let main = Point::new(2000., 100.);
        let dialog = fixture.open_beside(
            DialogRequest::NewMap,
            Some(main),
            Some(Size::new(1280., 800.)),
        );

        let shown = fixture.send(Message::Window(
            dialog,
            window::Event::Opened {
                position: Some(Point::new(1920. + 340., 150.)),
                size: Size::new(600., 500.),
                scale_factor: 1.,
            },
        ));

        assert!(
            matches!(shown, Action::Task(_)),
            "the dialog moves, then shows"
        );
        let placed = fixture.session.prefs.popup_windows.get(DialogKind::NewMap);
        assert_eq!(
            main + Vector::new(placed.off_x, placed.off_y),
            Point::new(1920. + 680., 300.),
            "the display's far corner: 1280 − 600 across, 800 − 500 down"
        );
    }

    #[test]
    fn a_dialog_with_nothing_saved_stays_where_centring_put_it() {
        let mut fixture = Fixture::blank();
        let main = Point::new(100., 50.);
        let dialog = fixture.open_beside(
            DialogRequest::NewMap,
            Some(main),
            Some(Size::new(1280., 800.)),
        );
        let centred = Point::new(430., 260.);

        fixture.send(Message::Window(
            dialog,
            window::Event::Opened {
                position: Some(centred),
                size: Size::new(420., 280.),
                scale_factor: 1.,
            },
        ));

        let placed = fixture.session.prefs.popup_windows.get(DialogKind::NewMap);
        assert_eq!(
            (placed.off_x, placed.off_y),
            (330., 210.),
            "centred, less the main window's corner"
        );
    }
}
