//! Session sidebar. Only inspect recent transcript rows on the paint path.

use super::{AgentView, SidebarTab};
use crate::chat::ChatEntry;
use crate::chrome::format_token_count;
use crate::theme::ThemeColor::{Accent, BorderMuted, Error, Muted, Success, Text, Warning};
use crate::tool_card::{format_bash_duration, panel_status, PanelStatus};
use crate::width::{pad_line, truncate_line};
use crate::Line;

const MAX_RECENT_ENTRIES: usize = 256;

pub(super) fn render(view: &AgentView, width: usize, height: usize) -> Vec<Line> {
    let theme = &view.theme;
    let selected = view.sidebar_tab.unwrap_or(SidebarTab::Agents);
    let tab = |id, title: &str| {
        if id == selected {
            theme.bold(theme.fg(Accent, title))
        } else {
            theme.fg(Muted, title)
        }
    };
    let mut rows = vec![vec![
        tab(SidebarTab::Agents, "F2 Sottoagenti"),
        theme.fg(BorderMuted, "  │  "),
        tab(SidebarTab::Calls, "F3 Chiamate"),
    ]];
    if let Some(model) = &view.chrome.model_id {
        rows.push(vec![theme.fg(Muted, "Modello   "), theme.fg(Text, model)]);
    }
    if let Some(usage) = &view.chrome.context {
        let used = format_token_count(usage.tokens);
        let total = format_token_count(usage.context_window);
        rows.push(vec![
            theme.fg(Muted, "Contesto  "),
            theme.fg(
                Text,
                format!("{used} / {total} token · {:.0}%", usage.percent()),
            ),
        ]);
    }
    if let Some(label) = &view.plugin_label {
        rows.push(vec![
            theme.fg(Muted, "Stato     "),
            theme.fg(Warning, label),
        ]);
    }
    let shells = view
        .chrome
        .activity
        .as_ref()
        .map_or(&[][..], |dock| dock.shells.as_slice());
    if !shells.is_empty() {
        rows.push(vec![
            theme.fg(Warning, format!("Shell attive: {}", shells.len()))
        ]);
    }
    rows.push(vec![
        theme.fg(BorderMuted, "─".repeat(width.saturating_sub(2)))
    ]);
    match selected {
        SidebarTab::Agents => {
            if view.sidebar_agents.is_empty() {
                rows.push(vec![theme.fg(Muted, "Nessun sottoagente")]);
            }
            for agent in &view.sidebar_agents {
                if rows.len() >= height {
                    break;
                }
                rows.push(vec![
                    theme.fg(Accent, format!("{} · ", agent.status)),
                    theme.bold(theme.fg(Text, &agent.name)),
                ]);
                if !agent.model.is_empty() {
                    rows.push(vec![theme.fg(Muted, format!("  {}", agent.model))]);
                }
            }
            for shell in shells.iter().take(height.saturating_sub(rows.len())) {
                rows.push(vec![theme.fg(Warning, "$ "), theme.fg(Text, shell)]);
            }
        }
        SidebarTab::Calls => {
            let start = rows.len();
            for entry in view.chat.iter().rev().take(MAX_RECENT_ENTRIES) {
                if rows.len() >= height {
                    break;
                }
                let ChatEntry::Tool(card) = entry else {
                    continue;
                };
                let (color, label) = match panel_status(card) {
                    PanelStatus::Queued => (Muted, "In coda"),
                    PanelStatus::Running => (Warning, "In corso"),
                    PanelStatus::Done => (Success, "Conclusa"),
                    PanelStatus::Error => (Error, "Errore"),
                };
                let mut row = vec![
                    theme.fg(color, label),
                    theme.fg(Text, format!(" · {}", card.name)),
                ];
                if let Some(started) = card.started_at {
                    let elapsed = card
                        .ended_at
                        .unwrap_or_else(std::time::Instant::now)
                        .saturating_duration_since(started);
                    if !elapsed.is_zero() {
                        row.push(theme.fg(
                            Muted,
                            format!(" · {}", format_bash_duration(elapsed.as_millis())),
                        ));
                    }
                }
                rows.push(row);
            }
            if rows.len() == start {
                rows.push(vec![theme.fg(Muted, "Nessuna chiamata recente")]);
            }
        }
    }
    rows.resize_with(height, Vec::new);
    for row in &mut rows {
        let mut line = Vec::new();
        if width > 0 {
            line.push(theme.fg(BorderMuted, "│"));
        }
        if width > 2 {
            line.push(crate::Span::raw(" "));
            line.extend(truncate_line(row, width - 2, "…"));
        }
        *row = pad_line(line, width);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ColorMode, Theme};
    use crate::tool_card::{ToolCallCard, ToolResultView};
    use crate::view::SidebarAgent;
    use std::time::{Duration, Instant};

    #[test]
    fn switching_tabs_replaces_agent_rows_with_timed_calls_in_the_same_space() {
        let mut view = AgentView::new(Theme::builtin("prime", ColorMode::TrueColor));
        view.sidebar_agents.push(SidebarAgent {
            name: "analisi".into(),
            status: "In corso".into(),
            model: "歯".repeat(40),
        });
        let start = Instant::now();
        view.chat.push(ChatEntry::Tool(Box::new(ToolCallCard {
            id: "1".into(),
            name: "bash".into(),
            args: serde_json::Value::Null,
            started: true,
            started_at: Some(start),
            ended_at: Some(start + Duration::from_secs(2)),
            result: Some(ToolResultView {
                is_error: true,
                ..ToolResultView::default()
            }),
            result_partial: false,
            aborted: false,
        })));
        for (tab, present, absent) in [
            (SidebarTab::Agents, "In corso · analisi", "bash"),
            (SidebarTab::Calls, "Errore · bash · 2.0s", "analisi"),
        ] {
            view.sidebar_tab = Some(tab);
            let lines = render(&view, 35, 10);
            assert_eq!(lines.len(), 10);
            assert!(lines.iter().all(|row| crate::width::line_width(row) == 35));
            let text: String = lines
                .iter()
                .flatten()
                .map(|span| span.content.as_str())
                .collect();
            assert!(text.contains(present));
            assert!(!text.contains(absent));
        }
    }
}
