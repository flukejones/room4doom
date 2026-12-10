use std::rc::Rc;

use iced::Element;
use iced::widget::{Row, Widget as _, mouse_area};

use super::Menu;
use crate::overlay::dropdown;
use crate::widgets::{label, tool_button};

pub fn menu_bar<'a, A: Clone, M: Clone + 'a>(
    menu: &'a Menu<A>,
    open: Option<usize>,
    on_open: impl Fn(Option<usize>) -> M + 'a,
    on_action: impl Fn(A) -> M + 'a,
) -> Element<'a, M> {
    let on_action = Rc::new(on_action);
    let titles = menu
        .titles
        .iter()
        .enumerate()
        .map(|(index, (title, entries))| {
            let selected = open == Some(index);
            let text: Element<'a, M> = label(title.as_str()).boxed();
            let area = mouse_area(
                tool_button(text, selected).on_press(on_open((!selected).then_some(index))),
            );
            let trigger: Element<'a, M> = if open.is_some() && !selected {
                area.on_enter(on_open(Some(index))).boxed()
            } else {
                area.boxed()
            };
            let on_action = Rc::clone(&on_action);
            dropdown(
                trigger,
                selected,
                entries,
                move |action| on_action(action),
                on_open(None),
            )
        });
    Row::with_children(titles).boxed()
}

#[cfg(test)]
mod tests {
    use iced::{Event, mouse};
    use iced_test::simulator;

    use super::*;
    use crate::menu::{MenuEntry, MenuRow};

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Open(Option<usize>),
        Action(usize),
    }

    fn entries(action: usize) -> Vec<MenuEntry<usize>> {
        vec![MenuEntry::Item(MenuRow::new(
            format!("Row {action}"),
            action,
        ))]
    }

    #[test]
    fn hovering_another_title_switches_the_open_menu() {
        let menu = Menu {
            titles: vec![
                ("File".to_owned(), entries(1)),
                ("Edit".to_owned(), entries(2)),
            ],
        };
        let mut ui = simulator(menu_bar(&menu, Some(0), Msg::Open, Msg::Action));
        let edit = ui.find("Edit").expect("Edit title").bounds().center();
        ui.point_at(edit);
        ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
            position: edit,
        })]);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Msg::Open(Some(1))]);
    }
}
