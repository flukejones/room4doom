//! Typed values exchanged between editor domain callbacks and native views.

use iced::widget::image::Handle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolKind {
    #[default]
    Select,
    SelectVertex,
    SelectLine,
    SelectThing,
    SelectSector,
    Line,
    Rect,
    Triangle,
    Ngon,
    Thing,
    Sector,
    Launch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SectorFill {
    #[default]
    None,
    Colour,
    Texture,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillFilter {
    #[default]
    All,
    Easy,
    Normal,
    Hard,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GfxEntry {
    pub name: String,
    /// `None` for the "-" entry and for an asset that will not decode.
    pub thumb: Option<Handle>,
    pub tex_w: i32,
    pub tex_h: i32,
}
