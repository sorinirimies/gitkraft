use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem};

use crate::app::App;

/// Render the stash list in the sidebar below the branches list.
pub fn render(app: &mut App, frame: &mut Frame, area: Rect) {
    let theme = app.theme();
    let is_active = app.active_pane == crate::app::ActivePane::Stash;
    let border_color = if is_active {
        theme.border_active
    } else {
        theme.border_inactive
    };

    let filter = if app.stash_filter.is_empty() {
        String::new()
    } else {
        format!("/{} ", app.stash_filter)
    };
    let title = if is_active && !app.tab().stashes.is_empty() {
        format!(
            " Stashes ({}) [Enter=pop  d=drop] ",
            app.tab().stashes.len()
        )
    } else {
        format!(" Stashes ({}) {filter}", app.tab().stashes.len())
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.bg));

    if app.tab().stashes.is_empty() {
        let items: Vec<ListItem> = vec![ListItem::new(Line::from(Span::styled(
            "  No stashes",
            Style::default().fg(theme.text_muted),
        )))];
        let list = List::new(items).block(block);
        frame.render_widget(list, area);
        return;
    }

    let visible = app.visible_stashes();
    if visible.is_empty() {
        let items = vec![ListItem::new(Line::from(Span::styled(
            "  No stash matches",
            Style::default().fg(theme.text_muted),
        )))];
        frame.render_widget(List::new(items).block(block), area);
        return;
    }
    let items: Vec<ListItem> = visible
        .iter()
        .map(|&i| &app.tab().stashes[i])
        .map(|entry| {
            let truncated_msg = entry.short_message(40);

            let line = Line::from(vec![
                Span::styled(
                    format!("{}:", entry.index),
                    Style::default()
                        .fg(theme.warning)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" {}", truncated_msg),
                    Style::default().fg(theme.text_primary),
                ),
            ]);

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

    let sel = app.tab().stash_list_state.selected();
    app.stash_view_state
        .select(sel.and_then(|s| visible.iter().position(|&v| v == s)));
    frame.render_stateful_widget(list, area, &mut app.stash_view_state);
}
