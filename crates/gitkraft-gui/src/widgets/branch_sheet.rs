//! The branch sheet: opened from the branch in the status bar, docked bottom-right. It lists the
//! local branches with a search box; expanded, it grows upward and adds the remote branches.

use gitkraft_core::BranchType;
use iced::widget::{
    Space, button, column, container, mouse_area, row, scrollable, text, text_input,
};
use iced::{Alignment, Element, Length};

use crate::icons;
use crate::message::Message;
use crate::state::GitKraft;
use crate::theme;
use crate::view_utils;

/// Whether `name` matches the search `query` (case-insensitive substring; empty matches all).
#[must_use]
pub(crate) fn matches(name: &str, query: &str) -> bool {
    let q = query.trim();
    q.is_empty() || name.to_lowercase().contains(&q.to_lowercase())
}

const WIDTH: f32 = 340.0;
const COLLAPSED_H: f32 = 300.0;
/// Status bar plus the gap above it.
const BAR_H: f32 = 34.0;

/// The sheet over `base` (the page) when it is open.
pub(crate) fn overlay<'a>(state: &'a GitKraft, base: Element<'a, Message>) -> Element<'a, Message> {
    if !state.branch_sheet_open {
        return base;
    }
    let backdrop = mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .style(theme::backdrop_style),
    )
    .on_press(Message::CloseBranchSheet);
    let height = if state.branch_sheet_expanded {
        (state.window_height - BAR_H - 60.0).max(COLLAPSED_H)
    } else {
        COLLAPSED_H
    };
    let sheet = container(sheet(state))
        .width(Length::Fixed(WIDTH))
        .height(Length::Fixed(height))
        .style(theme::context_menu_style);
    let docked = container(sheet)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .padding(iced::Padding {
            top: 0.0,
            right: 10.0,
            bottom: BAR_H,
            left: 0.0,
        });
    iced::widget::stack![base, backdrop, docked].into()
}

fn sheet(state: &GitKraft) -> Element<'_, Message> {
    let tab = state.active_tab();
    let c = state.colors();
    let q = state.branch_sheet_query.as_str();

    let chevron = if state.branch_sheet_expanded {
        icons::CHEVRON_DOWN
    } else {
        icons::CHEVRON_RIGHT
    };
    let head = row![
        icon!(icons::GIT_BRANCH, 13, c.accent),
        Space::new().width(6),
        text("Branches").size(13).color(c.text_primary),
        Space::new().width(Length::Fill),
        text(if state.branch_sheet_expanded {
            "Local + remote"
        } else {
            "Local"
        })
        .size(10)
        .color(c.muted),
        Space::new().width(6),
        button(icon!(chevron, 12, c.text_secondary))
            .padding([2, 6])
            .style(theme::icon_button)
            .on_press(Message::ToggleBranchSheetExpanded),
        button(icon!(icons::X_CIRCLE, 12, c.text_secondary))
            .padding([2, 6])
            .style(theme::icon_button)
            .on_press(Message::CloseBranchSheet),
    ]
    .align_y(Alignment::Center);

    let search = text_input("Search branches…", q)
        .on_input(Message::BranchSheetQuery)
        .padding(5)
        .size(12);

    let item = |name: &str, current: bool, remote: bool| -> Element<'_, Message> {
        let (ic, color) = if current {
            (icon!(icons::CHECK_CIRCLE_FILL, 11, c.green), c.green)
        } else if remote {
            (icon!(icons::CLOUD, 11, c.muted), c.text_secondary)
        } else {
            (icon!(icons::GIT_BRANCH, 11, c.muted), c.text_primary)
        };
        let msg = if current {
            Message::CloseBranchSheet
        } else {
            Message::BranchSheetCheckout(name.to_string(), remote)
        };
        button(
            row![
                ic,
                Space::new().width(6),
                text(name.to_string())
                    .size(12)
                    .color(color)
                    .wrapping(iced::widget::text::Wrapping::None)
            ]
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .width(Length::Fill)
        .style(theme::ghost_button)
        .on_press(msg)
        .into()
    };

    let section = |label: &str| -> Element<'_, Message> {
        text(label.to_string()).size(10).color(c.muted).into()
    };

    let mut list = column![].spacing(1).width(Length::Fill);
    let locals: Vec<_> = tab
        .branches
        .iter()
        .filter(|b| b.branch_type == BranchType::Local && matches(&b.name, q))
        .collect();
    if state.branch_sheet_expanded {
        list = list.push(section("LOCAL"));
    }
    for b in &locals {
        list = list.push(item(&b.name, b.is_head, false));
    }
    if locals.is_empty() {
        list = list.push(view_utils::empty_list_hint(
            "No local branches match",
            c.muted,
        ));
    }
    if state.branch_sheet_expanded {
        list = list.push(Space::new().height(6)).push(section("REMOTE"));
        let remotes: Vec<_> = tab
            .branches
            .iter()
            .filter(|b| b.branch_type == BranchType::Remote && matches(&b.name, q))
            .collect();
        for b in &remotes {
            list = list.push(item(&b.name, false, true));
        }
        if remotes.is_empty() {
            list = list.push(view_utils::empty_list_hint(
                "No remote branches match",
                c.muted,
            ));
        }
    }

    column![
        head,
        search,
        scrollable(list)
            .height(Length::Fill)
            .direction(view_utils::thin_scrollbar())
            .style(theme::overlay_scrollbar),
    ]
    .spacing(6)
    .padding(10)
    .into()
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn search_is_a_case_insensitive_substring_and_empty_matches_all() {
        assert!(matches("feature/Login", "login"));
        assert!(matches("origin/main", " MAIN "));
        assert!(matches("anything", ""));
        assert!(!matches("main", "dev"));
    }
}
