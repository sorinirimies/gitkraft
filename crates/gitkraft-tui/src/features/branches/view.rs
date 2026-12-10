use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem};

use crate::app::{ActivePane, App};
use gitkraft_core::BranchType;

/// Render the branches list in the sidebar area.
pub fn render(app: &mut App, frame: &mut Frame, area: Rect) {
    let theme = app.theme();
    let is_active = app.active_pane == ActivePane::Branches;

    let border_color = if is_active {
        theme.border_active
    } else {
        theme.border_inactive
    };

    let title = if app.branch_filter.is_empty() {
        " Branches ".to_string()
    } else {
        format!(" Branches /{} ", app.branch_filter)
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.bg));

    if app.tab().branches.is_empty() {
        let items: Vec<ListItem> = vec![ListItem::new(Line::from(Span::styled(
            "  No branches",
            Style::default().fg(theme.text_muted),
        )))];
        let list = List::new(items).block(block);
        frame.render_widget(list, area);
        return;
    }

    let visible = app.visible_branches();
    if visible.is_empty() {
        let items = vec![ListItem::new(Line::from(Span::styled(
            "  No branch matches",
            Style::default().fg(theme.text_muted),
        )))];
        frame.render_widget(List::new(items).block(block), area);
        return;
    }
    let items: Vec<ListItem> = visible
        .iter()
        .map(|&i| &app.tab().branches[i])
        .map(|branch| {
            let (prefix, style) = if branch.is_head {
                (
                    "* ",
                    Style::default()
                        .fg(theme.success)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                match branch.branch_type {
                    BranchType::Local => ("  ", Style::default().fg(theme.text_primary)),
                    BranchType::Remote => ("  ", Style::default().fg(theme.text_muted)),
                }
            };

            let icon = match branch.branch_type {
                BranchType::Local => "",
                BranchType::Remote => "⇄ ",
            };

            let mut spans = vec![
                Span::styled(prefix, style),
                Span::styled(icon, style),
                Span::styled(branch.name.clone(), style),
            ];

            // Upstream ahead/behind badge for local branches
            if let Some(status) = branch.upstream_status() {
                let badge_color = if status == "✓" {
                    theme.success
                } else if status.contains('↓') && !status.contains('↑') {
                    theme.error
                } else if status.contains('↑') && !status.contains('↓') {
                    theme.success
                } else {
                    theme.warning // both ahead and behind (diverged)
                };
                spans.push(Span::styled(
                    format!(" {status}"),
                    Style::default().fg(badge_color),
                ));
            }

            let line = Line::from(spans);

            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(
            Style::default()
                .bg(theme.sel_bg)
                .add_modifier(Modifier::REVERSED),
        )
        .highlight_symbol("▶ ");

    let sel = app.tab().branch_list_state.selected();
    app.branch_view_state
        .select(sel.and_then(|s| visible.iter().position(|&v| v == s)));
    frame.render_stateful_widget(list, area, &mut app.branch_view_state);
}
