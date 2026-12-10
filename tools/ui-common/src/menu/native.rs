use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_channel::{Receiver, Sender};
use iced::futures::{Stream, StreamExt as _};
use iced::keyboard::{Key, Modifiers};
use iced::{Subscription, Task, window};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSMenuItemValidation,
};
use objc2_foundation::NSString;

use super::{Menu, MenuEntry};
use crate::next_id;

#[derive(Clone, Copy)]
struct RowState {
    enabled: bool,
    text_edit: bool,
}

enum Node {
    Action {
        label: String,
        key: String,
        mask: NSEventModifierFlags,
        checked: bool,
        tag: usize,
    },
    Separator,
    Submenu {
        label: String,
        nodes: Vec<Self>,
    },
}

#[derive(Clone)]
pub struct NativeMenu<A> {
    id: u64,
    revision: u64,
    tags: Receiver<usize>,
    actions: Arc<[A]>,
    text_focus: Arc<AtomicBool>,
}

struct Table<A> {
    actions: Vec<A>,
    rows: Vec<RowState>,
}

struct Ivars {
    tags: Sender<usize>,
    text_focus: Arc<AtomicBool>,
    rows: Box<[RowState]>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and `MenuTarget` implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct MenuTarget;

    impl MenuTarget {
        // SAFETY: AppKit sends a menu item's action with that `NSMenuItem` as the sender.
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, item: &NSMenuItem) {
            if let Ok(tag) = usize::try_from(item.tag()) {
                // A closed channel means a newer install replaced this menu.
                let _ = self.ivars().tags.try_send(tag);
            }
        }
    }

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for MenuTarget {}

    // SAFETY: `validateMenuItem:` is implemented below with the protocol's signature.
    unsafe impl NSMenuItemValidation for MenuTarget {
        // SAFETY: the signature matches the protocol's `validateMenuItem:`.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let ivars = self.ivars();
            let text_focus = ivars.text_focus.load(Ordering::Relaxed);
            usize::try_from(item.tag())
                .ok()
                .and_then(|tag| ivars.rows.get(tag))
                .is_some_and(|row| row.enabled && !(row.text_edit && text_focus))
        }
    }
);

impl<A: Clone + Send + Sync + 'static> NativeMenu<A> {
    pub fn new() -> Self {
        // Closed until `install` supplies a sender.
        let (_, tags) = async_channel::unbounded();
        Self {
            id: next_id(),
            revision: 0,
            tags,
            actions: Arc::new([]),
            text_focus: Arc::new(AtomicBool::new(false)),
        }
    }

    // window::run skips an unopened window; call after the window's Opened event.
    pub fn install(&mut self, window: window::Id, menu: &Menu<A>) -> Task<()> {
        let mut table = Table {
            actions: Vec::new(),
            rows: Vec::new(),
        };
        let titles: Vec<Node> = menu
            .titles
            .iter()
            .map(|(label, entries)| table.submenu(label, entries))
            .collect();
        let (sender, tags) = async_channel::unbounded();
        let ivars = Ivars {
            tags: sender,
            text_focus: Arc::clone(&self.text_focus),
            rows: table.rows.into_boxed_slice(),
        };
        self.tags = tags;
        self.actions = table.actions.into();
        self.revision += 1;
        window::run(window, move |_| install_main_menu(&titles, ivars))
    }

    pub fn set_text_focus(&self, focused: bool) {
        self.text_focus.store(focused, Ordering::Relaxed);
    }

    pub fn subscription(&self) -> Subscription<A> {
        Subscription::run_with(self.clone(), actions::<A>)
    }
}

impl<A: Clone + Send + Sync + 'static> Default for NativeMenu<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A> Hash for NativeMenu<A> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.id, self.revision).hash(state);
    }
}

impl<A: Clone> Table<A> {
    fn submenu(&mut self, label: &str, entries: &[MenuEntry<A>]) -> Node {
        Node::Submenu {
            label: label.to_owned(),
            nodes: entries.iter().map(|entry| self.node(entry)).collect(),
        }
    }

    fn node(&mut self, entry: &MenuEntry<A>) -> Node {
        match entry {
            MenuEntry::Item(row) => {
                let tag = self.actions.len();
                self.actions.push(row.action.clone());
                self.rows.push(RowState {
                    enabled: row.enabled,
                    text_edit: row.text_edit,
                });
                let (key, mask) = row.shortcut.as_ref().map_or_else(
                    || (String::new(), NSEventModifierFlags::empty()),
                    |shortcut| {
                        (
                            key_equivalent(&shortcut.key),
                            modifier_mask(shortcut.modifiers),
                        )
                    },
                );
                Node::Action {
                    label: row.label.clone(),
                    key,
                    mask,
                    checked: row.checked,
                    tag,
                }
            }
            MenuEntry::Separator => Node::Separator,
            MenuEntry::Submenu {
                label,
                entries,
            } => self.submenu(label, entries),
        }
    }
}

// An uppercase key equivalent implies Shift; the modifier mask carries it instead.
fn key_equivalent(key: &Key) -> String {
    match key.as_ref() {
        Key::Character(character) => character.to_lowercase(),
        Key::Named(_) | Key::Unidentified => String::new(),
    }
}

fn modifier_mask(modifiers: Modifiers) -> NSEventModifierFlags {
    [
        (modifiers.shift(), NSEventModifierFlags::Shift),
        (modifiers.control(), NSEventModifierFlags::Control),
        (modifiers.alt(), NSEventModifierFlags::Option),
        (modifiers.logo(), NSEventModifierFlags::Command),
    ]
    .into_iter()
    .filter_map(|(held, flag)| held.then_some(flag))
    .collect()
}

fn install_main_menu(titles: &[Node], ivars: Ivars) {
    let mtm = MainThreadMarker::new().expect("window::run runs on the main thread");
    let target = MenuTarget::new(mtm, ivars);
    let main_menu = NSMenu::new(mtm);
    for title in titles {
        main_menu.addItem(&menu_item(mtm, &target, title));
    }
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&main_menu));
}

impl MenuTarget {
    fn new(mtm: MainThreadMarker, ivars: Ivars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject's `init` initialises a freshly allocated subclass instance.
        unsafe { msg_send![super(this), init] }
    }
}

fn menu_item(mtm: MainThreadMarker, target: &MenuTarget, node: &Node) -> Retained<NSMenuItem> {
    match node {
        Node::Action {
            label,
            key,
            mask,
            checked,
            tag,
        } => {
            // SAFETY: `menuAction:` is a selector `MenuTarget` implements.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(label),
                    Some(sel!(menuAction:)),
                    &NSString::from_str(key),
                )
            };
            item.setKeyEquivalentModifierMask(*mask);
            item.setTag(*tag as isize);
            if *checked {
                item.setState(NSControlStateValueOn);
            }
            let object: &AnyObject = target;
            // SAFETY: `MenuTarget` implements the item's action and `validateMenuItem:`.
            unsafe { item.setTarget(Some(object)) };
            // SAFETY: any object suits representedObject; retaining it keeps the weak target alive.
            unsafe { item.setRepresentedObject(Some(object)) };
            item
        }
        Node::Separator => NSMenuItem::separatorItem(mtm),
        Node::Submenu {
            label,
            nodes,
        } => {
            let title = NSString::from_str(label);
            let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
            for node in nodes {
                submenu.addItem(&menu_item(mtm, target, node));
            }
            let item = NSMenuItem::new(mtm);
            item.setTitle(&title);
            item.setSubmenu(Some(&submenu));
            item
        }
    }
}

// `Subscription::map` rejects capturing closures, so the table lookup lives in the stream.
fn actions<A: Clone + Send + Sync + 'static>(
    menu: &NativeMenu<A>,
) -> impl Stream<Item = A> + use<A> {
    let table = Arc::clone(&menu.actions);
    menu.tags.clone().map(move |tag| table[tag].clone())
}
