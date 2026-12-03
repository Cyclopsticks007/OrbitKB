use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Full JSON Canvas 1.0 (Obsidian `.canvas`) document representation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CanvasDoc {
    #[serde(default)]
    pub nodes: Vec<CanvasNode>,
    #[serde(default)]
    pub edges: Vec<CanvasEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subpath: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl CanvasNode {
    pub fn display_title(&self) -> String {
        match self.node_type.as_str() {
            "file" => self
                .file
                .as_deref()
                .map(|f| {
                    std::path::Path::new(f)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(f)
                        .to_string()
                })
                .unwrap_or_else(|| "File".to_string()),
            "link" => self.url.clone().unwrap_or_else(|| "Link".to_string()),
            "group" => self.label.clone().unwrap_or_else(|| "Group".to_string()),
            _ => self
                .text
                .as_deref()
                .and_then(|t| t.lines().find(|l| !l.trim().is_empty()))
                .map(|l| l.trim_start_matches('#').trim().to_string())
                .unwrap_or_else(|| "Card".to_string()),
        }
    }

    pub fn body_lines(&self) -> Vec<String> {
        match self.node_type.as_str() {
            "file" => self
                .file
                .as_deref()
                .map(|f| vec![f.to_string()])
                .unwrap_or_default(),
            "link" => self
                .url
                .as_deref()
                .map(|u| vec![u.to_string()])
                .unwrap_or_default(),
            "group" => Vec::new(),
            _ => {
                let Some(txt) = self.text.as_deref() else {
                    return Vec::new();
                };
                let mut lines = txt.lines().filter(|l| !l.trim().is_empty());
                let _first = lines.next();
                lines.map(|l| l.trim().to_string()).collect()
            }
        }
    }

    pub fn anchor_point(&self, side: Option<&str>) -> (f64, f64) {
        let x = self.x as f64;
        let y = self.y as f64;
        let w = self.width.max(20) as f64;
        let h = self.height.max(20) as f64;
        match side.unwrap_or("right") {
            "top" => (x + w / 2.0, y),
            "bottom" => (x + w / 2.0, y + h),
            "left" => (x, y + h / 2.0),
            _ => (x + w, y + h / 2.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEdge {
    pub id: String,
    #[serde(rename = "fromNode")]
    pub from_node: String,
    #[serde(rename = "fromSide", skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    #[serde(rename = "toNode")]
    pub to_node: String,
    #[serde(rename = "toSide", skip_serializing_if = "Option::is_none")]
    pub to_side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl CanvasDoc {
    pub fn parse_json(raw: &str) -> Result<Self> {
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str::<CanvasDoc>(raw).context("Invalid .canvas JSON")
    }

    pub fn to_pretty_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    /// Return `(min_x, max_x, min_y, max_y)` enclosing all cards with margin.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        if self.nodes.is_empty() {
            return (-300.0, 300.0, -200.0, 200.0);
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for n in &self.nodes {
            let x1 = n.x as f64;
            let y1 = n.y as f64;
            let x2 = (n.x + n.width.max(40)) as f64;
            let y2 = (n.y + n.height.max(30)) as f64;
            min_x = min_x.min(x1);
            max_x = max_x.max(x2);
            min_y = min_y.min(y1);
            max_y = max_y.max(y2);
        }
        let pad_x = ((max_x - min_x) * 0.10).max(50.0);
        let pad_y = ((max_y - min_y) * 0.12).max(40.0);
        (min_x - pad_x, max_x + pad_x, min_y - pad_y, max_y + pad_y)
    }

    pub fn add_text_node(&mut self, text: String, x: i64, y: i64) -> usize {
        let id = self.next_unique_id("node");
        self.nodes.push(CanvasNode {
            id,
            node_type: "text".to_string(),
            x,
            y,
            width: 260,
            height: 120,
            color: Some("4".to_string()),
            text: Some(text),
            file: None,
            subpath: None,
            url: None,
            label: None,
        });
        self.nodes.len() - 1
    }

    pub fn add_file_node(&mut self, file: String, x: i64, y: i64) -> usize {
        let id = self.next_unique_id("file");
        self.nodes.push(CanvasNode {
            id,
            node_type: "file".to_string(),
            x,
            y,
            width: 280,
            height: 130,
            color: Some("5".to_string()),
            text: None,
            file: Some(file),
            subpath: None,
            url: None,
            label: None,
        });
        self.nodes.len() - 1
    }

    pub fn delete_node(&mut self, idx: usize) -> bool {
        if idx >= self.nodes.len() {
            return false;
        }
        let removed_id = self.nodes.remove(idx).id;
        self.edges
            .retain(|e| e.from_node != removed_id && e.to_node != removed_id);
        true
    }

    pub fn add_edge(&mut self, from_idx: usize, to_idx: usize, label: Option<String>) {
        if from_idx == to_idx || from_idx >= self.nodes.len() || to_idx >= self.nodes.len() {
            return;
        }
        let from_id = self.nodes[from_idx].id.clone();
        let to_id = self.nodes[to_idx].id.clone();
        let dx = (self.nodes[to_idx].x - self.nodes[from_idx].x).abs();
        let dy = (self.nodes[to_idx].y - self.nodes[from_idx].y).abs();
        let (from_side, to_side) = if dx >= dy {
            if self.nodes[to_idx].x >= self.nodes[from_idx].x {
                ("right", "left")
            } else {
                ("left", "right")
            }
        } else if self.nodes[to_idx].y >= self.nodes[from_idx].y {
            ("bottom", "top")
        } else {
            ("top", "bottom")
        };
        let id = self.next_unique_id("edge");
        self.edges.push(CanvasEdge {
            id,
            from_node: from_id,
            from_side: Some(from_side.to_string()),
            to_node: to_id,
            to_side: Some(to_side.to_string()),
            color: None,
            label,
        });
    }

    fn next_unique_id(&self, prefix: &str) -> String {
        let mut n = self.nodes.len() + self.edges.len() + 1;
        loop {
            let cand = format!("{}_{}", prefix, n);
            let exists = self.nodes.iter().any(|x| x.id == cand)
                || self.edges.iter().any(|x| x.id == cand);
            if !exists {
                return cand;
            }
            n += 1;
        }
    }
}
