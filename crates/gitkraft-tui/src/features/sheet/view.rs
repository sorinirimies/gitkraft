use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState};

use crate::app::App;
use gitkraft_core::BranchType;

/// Draws the sheet docked at the bottom right, above the status bar.
pub fn render(app: &App, frame: &mut Frame) {
    if !app.sheet_open {
        return;
    }
    let theme = app.theme();
    let full = frame.area();
    let w = 44.min(full.width);
    let avail = full.height.saturating_sub(1);
    let h = if app.sheet_expanded {
        avail.saturating_sub(2)
    } else {
        12.min(avail)
    }
    .max(5.min(avail));
    let area = Rect::new(
        full.x + full.width.saturating_sub(w),
        full.y + avail.saturating_sub(h),
        w,
        h,
    );
    frame.render_widget(Clear, area);

    let title = format!(
        " Branches{} · Tab {} ",
        if app.sheet_expanded { " + remote" } else { "" },
        if app.sheet_expanded { "less" } else { "more" }
    );
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.border_active))
        .style(Style::default().bg(theme.bg));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 2 {
        return;
    }

    let search = Line::from(vec![
        Span::styled("/ ", Style::default().fg(theme.warning)),
        Span::styled(
            app.sheet_query.clone(),
            Style::default().fg(theme.text_primary),
        ),
        Span::styled("█", Style::default().fg(theme.warning)),
    ]);
    frame.render_widget(
        ratatui::widgets::Paragraph::new(search),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );

    let rows = crate::features::sheet::events::rows(app);
    let list_area = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
    if rows.is_empty() {
        let none = ListItem::new(Span::styled(
            " No branch matches",
            Style::default().fg(theme.text_muted),
        ));
        frame.render_widget(List::new(vec![none]), list_area);
        return;
    }
    let items: Vec<ListItem> = rows
        .iter()
        .map(|&i| {
            let b = &app.tab().branches[i];
            let (mark, style) = if b.is_head {
                (
                    "* ",
                    Style::default()
                        .fg(theme.success)
                        .add_modifier(Modifier::BOLD),
                )
            } else if b.branch_type == BranchType::Remote {
                ("⇄ ", Style::default().fg(theme.text_muted))
            } else {
                ("  ", Style::default().fg(theme.text_primary))
            };
            ListItem::new(Line::from(Span::styled(format!("{mark}{}", b.name), style)))
        })
        .collect();
    let mut state = ListState::default();
    state.select(Some(app.sheet_selected.min(rows.len() - 1)));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(
                Style::default()
                    .bg(theme.sel_bg)
                    .add_modifier(Modifier::REVERSED),
            )
            .highlight_symbol("▶ "),
        list_area,
        &mut state,
    );
}
