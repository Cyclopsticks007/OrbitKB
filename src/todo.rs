use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Local};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TodoAction {
    Created,
    Checked,
    Unchecked,
    Edited,
}

impl TodoAction {
    pub fn label(self) -> &'static str {
        match self {
            TodoAction::Created => "created",
            TodoAction::Checked => "checked",
            TodoAction::Unchecked => "unchecked",
            TodoAction::Edited => "edited",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            TodoAction::Created => "+",
            TodoAction::Checked => "✓",
            TodoAction::Unchecked => "↺",
            TodoAction::Edited => "✎",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoEvent {
    pub action: TodoAction,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub done: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub history: Vec<TodoEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoDoc {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default = "now_rfc3339")]
    pub created_at: String,
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
    #[serde(default)]
    pub items: Vec<TodoItem>,
}

fn default_version() -> u32 {
    1
}

pub fn now_rfc3339() -> String {
    Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

impl Default for TodoDoc {
    fn default() -> Self {
        Self::new("Untitled ToDo")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoFilter {
    All,
    Open,
    Done,
}

impl TodoFilter {
    pub const ALL: [TodoFilter; 3] = [TodoFilter::All, TodoFilter::Open, TodoFilter::Done];

    pub fn next(self) -> Self {
        match self {
            TodoFilter::All => TodoFilter::Open,
            TodoFilter::Open => TodoFilter::Done,
            TodoFilter::Done => TodoFilter::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TodoFilter::All => "All",
            TodoFilter::Open => "Open",
            TodoFilter::Done => "Done",
        }
    }

    pub fn matches(self, done: bool) -> bool {
        match self {
            TodoFilter::All => true,
            TodoFilter::Open => !done,
            TodoFilter::Done => done,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoActivityEntry {
    pub at: String,
    pub action: TodoAction,
    pub item_text: String,
    pub source_list: Option<String>,
}

impl TodoDoc {
    pub fn new(title: impl Into<String>) -> Self {
        let now = now_rfc3339();
        Self {
            version: 1,
            title: title.into(),
            created_at: now.clone(),
            updated_at: now,
            items: Vec::new(),
        }
    }

    pub fn parse_json(raw: &str) -> Result<Self> {
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str(raw).context("Failed to parse .todo JSON document")
    }

    pub fn to_pretty_json(&self) -> Result<String> {
        let mut s = serde_json::to_string_pretty(self)
            .context("Failed to serialize .todo JSON document")?;
        s.push('\n');
        Ok(s)
    }

    fn next_id(&self) -> String {
        let max_num = self
            .items
            .iter()
            .filter_map(|it| it.id.strip_prefix("t_").and_then(|n| n.parse::<usize>().ok()))
            .max()
            .unwrap_or(0);
        format!("t_{}", max_num + 1)
    }

    pub fn add_item(&mut self, text: impl Into<String>) -> usize {
        let text = text.into().trim().to_string();
        let now = now_rfc3339();
        let id = self.next_id();
        self.items.push(TodoItem {
            id,
            text,
            done: false,
            created_at: now.clone(),
            completed_at: None,
            history: vec![TodoEvent {
                action: TodoAction::Created,
                at: now.clone(),
            }],
        });
        self.updated_at = now;
        self.items.len() - 1
    }

    /// Toggle an item's completion state, recording `completed_at` and appending to `history`.
    /// Returns the new `done` state if `idx` is valid.
    pub fn toggle_item(&mut self, idx: usize) -> Option<bool> {
        let item = self.items.get_mut(idx)?;
        let now = now_rfc3339();
        item.done = !item.done;
        if item.done {
            item.completed_at = Some(now.clone());
            item.history.push(TodoEvent {
                action: TodoAction::Checked,
                at: now.clone(),
            });
        } else {
            item.completed_at = None;
            item.history.push(TodoEvent {
                action: TodoAction::Unchecked,
                at: now.clone(),
            });
        }
        let new_done = item.done;
        self.updated_at = now;
        Some(new_done)
    }

    pub fn edit_item(&mut self, idx: usize, new_text: impl Into<String>) -> bool {
        let cleaned = new_text.into().trim().to_string();
        if cleaned.is_empty() {
            return false;
        }
        let Some(item) = self.items.get_mut(idx) else {
            return false;
        };
        if item.text == cleaned {
            return false;
        }
        let now = now_rfc3339();
        item.text = cleaned;
        item.history.push(TodoEvent {
            action: TodoAction::Edited,
            at: now.clone(),
        });
        self.updated_at = now;
        true
    }

    pub fn remove_item(&mut self, idx: usize) -> Option<TodoItem> {
        if idx >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(idx);
        self.updated_at = now_rfc3339();
        Some(removed)
    }

    pub fn move_item_up(&mut self, idx: usize) -> Option<usize> {
        if idx == 0 || idx >= self.items.len() {
            return None;
        }
        self.items.swap(idx, idx - 1);
        self.updated_at = now_rfc3339();
        Some(idx - 1)
    }

    pub fn move_item_down(&mut self, idx: usize) -> Option<usize> {
        if idx + 1 >= self.items.len() {
            return None;
        }
        self.items.swap(idx, idx + 1);
        self.updated_at = now_rfc3339();
        Some(idx + 1)
    }

    /// Returns `(done_count, total_count)`.
    pub fn counts(&self) -> (usize, usize) {
        let done = self.items.iter().filter(|i| i.done).count();
        (done, self.items.len())
    }

    pub fn completion_pct(&self) -> u16 {
        let (done, total) = self.counts();
        if total == 0 {
            0
        } else {
            ((done * 100) / total) as u16
        }
    }

    /// Collect all recorded events in reverse chronological order (newest first).
    pub fn activity_entries(&self, source_list: Option<&str>) -> Vec<TodoActivityEntry> {
        let mut out = Vec::new();
        for item in &self.items {
            if item.history.is_empty() {
                out.push(TodoActivityEntry {
                    at: item.created_at.clone(),
                    action: TodoAction::Created,
                    item_text: item.text.clone(),
                    source_list: source_list.map(|s| s.to_string()),
                });
                if let Some(done_at) = &item.completed_at {
                    out.push(TodoActivityEntry {
                        at: done_at.clone(),
                        action: TodoAction::Checked,
                        item_text: item.text.clone(),
                        source_list: source_list.map(|s| s.to_string()),
                    });
                }
            } else {
                for ev in &item.history {
                    out.push(TodoActivityEntry {
                        at: ev.at.clone(),
                        action: ev.action,
                        item_text: item.text.clone(),
                        source_list: source_list.map(|s| s.to_string()),
                    });
                }
            }
        }
        out.sort_by(|a, b| b.at.cmp(&a.at));
        out
    }
}

/// Format an RFC 3339 timestamp into a compact, human-friendly local date/time string.
pub fn format_todo_timestamp(rfc3339: &str) -> String {
    let Ok(parsed) = DateTime::parse_from_rfc3339(rfc3339) else {
        return rfc3339.chars().take(16).collect();
    };
    let dt: DateTime<Local> = parsed.with_timezone(&Local);
    let now = Local::now();
    let today = now.date_naive();
    let date = dt.date_naive();

    if date == today {
        format!("Today {}", dt.format("%H:%M"))
    } else if Some(date) == today.pred_opt() {
        format!("Yesterday {}", dt.format("%H:%M"))
    } else if dt.year() == now.year() {
        dt.format("%b %d %H:%M").to_string()
    } else {
        dt.format("%Y-%m-%d %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_doc_roundtrip_and_check_history() {
        let mut doc = TodoDoc::new("Release Tasks");
        let i0 = doc.add_item("Write todo schema");
        let i1 = doc.add_item("Build Todos tab");
        assert_eq!(doc.counts(), (0, 2));
        assert_eq!(doc.items[i0].id, "t_1");
        assert_eq!(doc.items[i1].id, "t_2");
        assert_eq!(doc.items[i0].history.len(), 1);
        assert_eq!(doc.items[i0].history[0].action, TodoAction::Created);

        // Check off item 0
        assert_eq!(doc.toggle_item(i0), Some(true));
        assert!(doc.items[i0].done);
        assert!(doc.items[i0].completed_at.is_some());
        assert_eq!(doc.counts(), (1, 2));
        assert_eq!(doc.completion_pct(), 50);
        assert_eq!(doc.items[i0].history.len(), 2);
        assert_eq!(doc.items[i0].history[1].action, TodoAction::Checked);

        // Uncheck item 0 — completed_at cleared, history preserved!
        assert_eq!(doc.toggle_item(i0), Some(false));
        assert!(!doc.items[i0].done);
        assert!(doc.items[i0].completed_at.is_none());
        assert_eq!(doc.items[i0].history.len(), 3);
        assert_eq!(doc.items[i0].history[2].action, TodoAction::Unchecked);

        // Re-check and serialize/deserialize
        assert_eq!(doc.toggle_item(i0), Some(true));
        let json = doc.to_pretty_json().expect("serialize todo");
        let parsed = TodoDoc::parse_json(&json).expect("parse todo");
        assert_eq!(parsed, doc);
        assert_eq!(parsed.items[0].history.len(), 4);
    }

    #[test]
    fn todo_edit_reorder_and_remove() {
        let mut doc = TodoDoc::new("Daily");
        doc.add_item("First");
        doc.add_item("Second");
        doc.add_item("Third");

        assert!(doc.edit_item(1, "Second (updated)"));
        assert_eq!(doc.items[1].text, "Second (updated)");
        assert_eq!(doc.items[1].history.last().unwrap().action, TodoAction::Edited);

        assert_eq!(doc.move_item_up(1), Some(0));
        assert_eq!(doc.items[0].text, "Second (updated)");
        assert_eq!(doc.move_item_down(0), Some(1));
        assert_eq!(doc.items[1].text, "Second (updated)");

        let removed = doc.remove_item(2).expect("remove item");
        assert_eq!(removed.text, "Third");
        assert_eq!(doc.items.len(), 2);
    }

    #[test]
    fn format_timestamp_handles_rfc3339_and_fallback() {
        let now = now_rfc3339();
        let formatted = format_todo_timestamp(&now);
        assert!(formatted.starts_with("Today "));
        assert_eq!(format_todo_timestamp("invalid"), "invalid");
    }
}
