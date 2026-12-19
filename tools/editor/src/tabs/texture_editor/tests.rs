use editor_core::PatchPlacement;
use iced::widget;
use iced::widget::image::Handle;
use ui_common::draft::{DraftKey, NumberEvent};

use super::{EditAction, Field, Message, TextureTab};
use crate::app::preferences::EditorPreferences;
use crate::app::session::Session;

/// The tab on doom1.wad's first texture set, with its first texture selected.
fn doom1_tab() -> (Session, TextureTab) {
    let mut session = Session::new(
        Some(test_utils::doom1_wad_path()),
        EditorPreferences::default(),
    );
    let mut tab = TextureTab::new();
    tab.activate(&mut session);
    assert_eq!(
        tab.current,
        Some(0),
        "doom1.wad's first texture set is not empty"
    );
    (session, tab)
}

fn send(tab: &mut TextureTab, session: &mut Session, messages: impl IntoIterator<Item = Message>) {
    for message in messages {
        let _ = tab.update(session, message);
    }
}

fn shown(tab: &TextureTab) -> Handle {
    tab.preview
        .as_ref()
        .map(|shown| shown.image.clone())
        .expect("the selected texture has a preview")
}

/// Whether `image` holds the only reference to its pixels.
fn sole_owner(image: &Handle) -> bool {
    match image {
        Handle::Rgba {
            pixels,
            ..
        } => pixels.is_unique(),
        Handle::Path(..) | Handle::Bytes(..) => panic!("previews are composed from pixels"),
    }
}

fn patches<'a>(session: &'a Session, tab: &TextureTab) -> &'a [PatchPlacement] {
    let index = tab.current.expect("a texture is selected");
    &session
        .assets
        .as_ref()
        .expect("doom1.wad assets load")
        .textures()[index]
        .patches
}

/// Width and height of the selected texture.
fn dimensions(session: &Session, tab: &TextureTab) -> (i32, i32) {
    let index = tab.current.expect("a texture is selected");
    let def = &session
        .assets
        .as_ref()
        .expect("doom1.wad assets load")
        .textures()[index];
    (def.width, def.height)
}

#[test]
fn closing_resources_evicts_current_and_pending_previews_while_hidden() {
    let (mut session, mut tab) = doom1_tab();
    let first = shown(&tab);
    assert!(!sole_owner(&first), "the tab holds the preview it shows");

    send(&mut tab, &mut session, [Message::Select(1)]);
    let second = shown(&tab);
    assert!(
        sole_owner(&first),
        "selecting another texture releases the old preview"
    );
    assert!(!sole_owner(&second), "the tab holds the new preview");

    session.invalidate_wad_caches();
    tab.close_resources();
    assert!(
        tab.preview.is_none() && tab.current.is_none(),
        "nothing stays selected"
    );
}

#[test]
fn entering_a_patch_name_adds_it_once_before_the_field_blurs() {
    let (mut session, mut tab) = doom1_tab();
    let before = patches(&session, &tab).len();

    send(
        &mut tab,
        &mut session,
        [
            Message::PatchNameInput("WALL00_1".to_owned()),
            Message::PatchNameSubmit,
            Message::PatchNameSubmit,
        ],
    );
    tab.commit_draft(&mut session);

    let after = patches(&session, &tab);
    assert_eq!(
        after.len(),
        before + 1,
        "a repeated Enter or the blur adds nothing more"
    );
    assert_eq!(
        after.last().map(|patch| patch.patch.as_str()),
        Some("WALL00_1")
    );
}

#[test]
fn a_step_acts_on_its_own_field_alone() {
    let (mut session, mut tab) = doom1_tab();
    let (width, height) = dimensions(&session, &tab);
    assert!(
        width != 51 && height != 77,
        "the typed values must change the texture"
    );

    let width_field = tab.numbers[&Field::Width].field.id().clone();
    send(
        &mut tab,
        &mut session,
        [
            Message::Number(Field::Width, NumberEvent::Input("50".to_owned())),
            Message::Draft {
                id: width_field,
                key: DraftKey::Step(1),
            },
        ],
    );
    assert_eq!(
        dimensions(&session, &tab),
        (51, height),
        "the step continues from the typed text"
    );
    send(&mut tab, &mut session, [Message::Edit(EditAction::Undo)]);
    assert_eq!(
        dimensions(&session, &tab),
        (width, height),
        "one undo returns the width from before the typing"
    );

    send(
        &mut tab,
        &mut session,
        [
            Message::Number(Field::Height, NumberEvent::Input("77".to_owned())),
            Message::Draft {
                id: widget::Id::new("not-a-texture-field"),
                key: DraftKey::Step(1),
            },
            Message::Number(Field::Width, NumberEvent::Step(1)),
        ],
    );
    assert_eq!(
        dimensions(&session, &tab),
        (width + 1, height),
        "only the stepped field changes"
    );
    assert_eq!(
        tab.numbers[&Field::Height].field.text(),
        "77",
        "the Height text stays pending"
    );
}
