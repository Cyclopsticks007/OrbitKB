use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::mindmap::GraphLayoutMode;
use crate::vault::VaultIndex;

#[derive(Debug, Clone)]
pub struct GraphOptions {
    pub local_mode: bool,
    pub max_hops: usize,
    pub show_orphans: bool,
    pub show_tags: bool,
    pub layout_mode: GraphLayoutMode,
    pub filter_query: String,
}

impl Default for GraphOptions {
    fn default() -> Self {
        Self {
            local_mode: true,
            max_hops: 2,
            show_orphans: true,
            show_tags: false,
            layout_mode: GraphLayoutMode::ForceDirected,
            filter_query: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub rel_path: String,
    pub label: String,
    pub folder: String,
    pub tags: Vec<String>,
    pub x: f64,
    pub y: f64,
    pub degree: usize,
    pub in_degree: usize,
    pub out_degree: usize,
    pub is_center: bool,
    pub is_tag_node: bool,
    pub is_orphan: bool,
    pub hop_distance: usize,
    pub color_group: usize,
}

#[derive(Debug, Clone)]
pub struct GraphEdge {
    pub from_idx: usize,
    pub to_idx: usize,
    pub is_tag_edge: bool,
}

#[derive(Debug, Clone)]
pub struct KnowledgeGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub local_mode: bool,
    pub max_hops: usize,
    pub layout_mode: GraphLayoutMode,
    pub show_orphans: bool,
    pub show_tags: bool,
    pub folder_groups: Vec<String>,
}

impl KnowledgeGraph {
    pub fn build(vault: &VaultIndex, center_rel: Option<&str>, opts: &GraphOptions) -> Self {
        // 1. Collect all notes matching filter query
        let q = opts.filter_query.trim().to_ascii_lowercase();
        let mut all_paths: Vec<String> = vault
            .notes
            .iter()
            .filter(|(rel, note)| {
                if q.is_empty() {
                    return true;
                }
                if let Some(tag_q) = q.strip_prefix('#') {
                    return note
                        .tags
                        .iter()
                        .any(|t| t.to_ascii_lowercase().contains(tag_q));
                }
                if let Some(path_q) = q.strip_prefix("path:") {
                    return rel.to_ascii_lowercase().contains(path_q);
                }
                rel.to_ascii_lowercase().contains(&q)
                    || note.stem.to_ascii_lowercase().contains(&q)
                    || note.display_title().to_ascii_lowercase().contains(&q)
                    || note.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
            })
            .map(|(rel, _)| rel.clone())
            .collect();
        all_paths.sort();
        let allowed_set: HashSet<&str> = all_paths.iter().map(|s| s.as_str()).collect();

        // 2. Build directed & undirected adjacency across notes
        let mut out_edges: HashMap<String, Vec<String>> = HashMap::new();
        let mut undirected: HashMap<String, HashSet<String>> = HashMap::new();

        for src_rel in &all_paths {
            let Some(note) = vault.notes.get(src_rel) else {
                continue;
            };
            for wl in &note.wikilinks {
                if let Some(dst_rel) = vault.resolve_link_target(&wl.target) {
                    if dst_rel != *src_rel && allowed_set.contains(dst_rel.as_str()) {
                        let list = out_edges.entry(src_rel.clone()).or_default();
                        if !list.contains(&dst_rel) {
                            list.push(dst_rel.clone());
                        }
                        undirected
                            .entry(src_rel.clone())
                            .or_default()
                            .insert(dst_rel.clone());
                        undirected
                            .entry(dst_rel)
                            .or_default()
                            .insert(src_rel.clone());
                    }
                }
            }
        }

        // 3. Scope selection (Local hop-BFS vs Global) + Orphan filtering
        let mut hop_map: HashMap<String, usize> = HashMap::new();
        let mut included_paths: Vec<String> = if opts.local_mode {
            if let Some(center) = center_rel.filter(|c| allowed_set.contains(*c)) {
                let mut q_bfs = VecDeque::new();
                hop_map.insert(center.to_string(), 0);
                q_bfs.push_back((center.to_string(), 0usize));
                while let Some((cur, d)) = q_bfs.pop_front() {
                    if d >= opts.max_hops {
                        continue;
                    }
                    if let Some(neighbors) = undirected.get(&cur) {
                        let mut sorted_n: Vec<&String> = neighbors.iter().collect();
                        sorted_n.sort();
                        for n in sorted_n {
                            if !hop_map.contains_key(n) {
                                hop_map.insert(n.clone(), d + 1);
                                q_bfs.push_back((n.clone(), d + 1));
                            }
                        }
                    }
                }
                let mut v: Vec<String> = hop_map.keys().cloned().collect();
                v.sort();
                v
            } else {
                all_paths
            }
        } else {
            // Compute hops from center even in Global mode so Radial layout works cleanly
            if let Some(center) = center_rel.filter(|c| allowed_set.contains(*c)) {
                let mut q_bfs = VecDeque::new();
                hop_map.insert(center.to_string(), 0);
                q_bfs.push_back((center.to_string(), 0usize));
                while let Some((cur, d)) = q_bfs.pop_front() {
                    if let Some(neighbors) = undirected.get(&cur) {
                        let mut sorted_n: Vec<&String> = neighbors.iter().collect();
                        sorted_n.sort();
                        for n in sorted_n {
                            if !hop_map.contains_key(n) {
                                hop_map.insert(n.clone(), d + 1);
                                q_bfs.push_back((n.clone(), d + 1));
                            }
                        }
                    }
                }
            }
            all_paths
        };

        if !opts.show_orphans {
            included_paths.retain(|p| {
                center_rel == Some(p.as_str())
                    || undirected.get(p).is_some_and(|s| !s.is_empty())
            });
        }

        // 4. Collect folder groups for Obsidian-style color coding
        let mut folders_set: BTreeSet<String> = BTreeSet::new();
        for p in &included_paths {
            folders_set.insert(top_folder(p));
        }
        let folder_groups: Vec<String> = folders_set.into_iter().collect();
        let folder_idx_map: HashMap<&str, usize> = folder_groups
            .iter()
            .enumerate()
            .map(|(i, f)| (f.as_str(), i))
            .collect();

        // 5. Optionally collect `#tag` nodes attached to included notes
        let mut tag_nodes: Vec<String> = Vec::new();
        if opts.show_tags {
            let mut tags_set: BTreeSet<String> = BTreeSet::new();
            for p in &included_paths {
                if let Some(note) = vault.notes.get(p) {
                    for t in &note.tags {
                        tags_set.insert(t.clone());
                    }
                }
            }
            tag_nodes = tags_set.into_iter().collect();
        }

        let note_count = included_paths.len();
        let total_n = note_count + tag_nodes.len();
        if total_n == 0 {
            return Self {
                nodes: Vec::new(),
                edges: Vec::new(),
                local_mode: opts.local_mode,
                max_hops: opts.max_hops,
                layout_mode: opts.layout_mode,
                show_orphans: opts.show_orphans,
                show_tags: opts.show_tags,
                folder_groups,
            };
        }

        let path_to_idx: HashMap<&str, usize> = included_paths
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_str(), i))
            .collect();
        let tag_to_idx: HashMap<&str, usize> = tag_nodes
            .iter()
            .enumerate()
            .map(|(i, t)| (t.as_str(), note_count + i))
            .collect();

        let mut edges = Vec::new();
        let mut in_deg = vec![0usize; total_n];
        let mut out_deg = vec![0usize; total_n];

        for (i, src) in included_paths.iter().enumerate() {
            if let Some(targets) = out_edges.get(src) {
                for dst in targets {
                    if let Some(&j) = path_to_idx.get(dst.as_str()) {
                        edges.push(GraphEdge {
                            from_idx: i,
                            to_idx: j,
                            is_tag_edge: false,
                        });
                        out_deg[i] += 1;
                        in_deg[j] += 1;
                    }
                }
            }
            if opts.show_tags {
                if let Some(note) = vault.notes.get(src) {
                    for t in &note.tags {
                        if let Some(&tj) = tag_to_idx.get(t.as_str()) {
                            edges.push(GraphEdge {
                                from_idx: i,
                                to_idx: tj,
                                is_tag_edge: true,
                            });
                            out_deg[i] += 1;
                            in_deg[tj] += 1;
                        }
                    }
                }
            }
        }

        // 6. Compute node positions (aspect-ratio-compensated for ~1.9:1 terminal cells!)
        let center_idx = center_rel.and_then(|c| path_to_idx.get(c).copied());
        let pos = match opts.layout_mode {
            GraphLayoutMode::RadialRings => {
                layout_radial_rings(
                    total_n,
                    note_count,
                    center_idx,
                    &included_paths,
                    &hop_map,
                    &edges,
                )
            }
            // The Link Map has its own renderer; global scope falls back to the force layout.
            GraphLayoutMode::ForceDirected | GraphLayoutMode::LinkMap => layout_force_directed(
                total_n,
                center_idx,
                opts.local_mode,
                &included_paths,
                &hop_map,
                &edges,
            ),
        };

        // 7. Assemble final GraphNode list
        let mut nodes = Vec::with_capacity(total_n);
        for (i, rel_path) in included_paths.into_iter().enumerate() {
            let note = vault.notes.get(&rel_path);
            let label = note
                .map(|n| n.stem.clone())
                .unwrap_or_else(|| rel_path.clone());
            let folder = top_folder(&rel_path);
            let color_group = *folder_idx_map.get(folder.as_str()).unwrap_or(&0);
            let tags = note.map(|n| n.tags.clone()).unwrap_or_default();
            let degree = in_deg[i] + out_deg[i];
            let is_center = center_rel == Some(rel_path.as_str());
            let hop_distance = *hop_map.get(&rel_path).unwrap_or(&99);

            nodes.push(GraphNode {
                rel_path,
                label,
                folder,
                tags,
                x: pos[i].0,
                y: pos[i].1,
                degree,
                in_degree: in_deg[i],
                out_degree: out_deg[i],
                is_center,
                is_tag_node: false,
                is_orphan: degree == 0,
                hop_distance,
                color_group,
            });
        }

        for (offset, tag) in tag_nodes.into_iter().enumerate() {
            let i = note_count + offset;
            let degree = in_deg[i] + out_deg[i];
            nodes.push(GraphNode {
                rel_path: format!("#{}", tag),
                label: format!("#{}", tag),
                folder: "Tags".to_string(),
                tags: vec![tag],
                x: pos[i].0,
                y: pos[i].1,
                degree,
                in_degree: in_deg[i],
                out_degree: out_deg[i],
                is_center: false,
                is_tag_node: true,
                is_orphan: degree == 0,
                hop_distance: 2,
                color_group: usize::MAX,
            });
        }

        Self {
            nodes,
            edges,
            local_mode: opts.local_mode,
            max_hops: opts.max_hops,
            layout_mode: opts.layout_mode,
            show_orphans: opts.show_orphans,
            show_tags: opts.show_tags,
            folder_groups,
        }
    }

    /// Return tight auto-fit bounding box `(min_x, max_x, min_y, max_y)` with generous padding
    /// so labels near borders are never clipped.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        if self.nodes.is_empty() {
            return (-100.0, 100.0, -60.0, 60.0);
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for n in &self.nodes {
            if n.x < min_x {
                min_x = n.x;
            }
            if n.x > max_x {
                max_x = n.x;
            }
            if n.y < min_y {
                min_y = n.y;
            }
            if n.y > max_y {
                max_y = n.y;
            }
        }
        let span_x = (max_x - min_x).max(60.0);
        let span_y = (max_y - min_y).max(40.0);
        // Extra right/left padding to leave room for node labels
        let pad_x = span_x * 0.28 + 24.0;
        let pad_y = span_y * 0.22 + 12.0;
        (min_x - pad_x, max_x + pad_x, min_y - pad_y, max_y + pad_y)
    }

    /// Return indices of all direct 1-hop neighbors of `idx`.
    pub fn neighbors_of(&self, idx: usize) -> HashSet<usize> {
        let mut set = HashSet::new();
        for e in &self.edges {
            if e.from_idx == idx {
                set.insert(e.to_idx);
            } else if e.to_idx == idx {
                set.insert(e.from_idx);
            }
        }
        set
    }
}

fn top_folder(rel_path: &str) -> String {
    match rel_path.split_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => "Root".to_string(),
    }
}

fn layout_radial_rings(
    total_n: usize,
    note_count: usize,
    center_idx: Option<usize>,
    included_paths: &[String],
    hop_map: &HashMap<String, usize>,
    _edges: &[GraphEdge],
) -> Vec<(f64, f64)> {
    let mut pos = vec![(0.0, 0.0); total_n];
    let mut rings: HashMap<usize, Vec<usize>> = HashMap::new();

    for i in 0..total_n {
        if center_idx == Some(i) {
            rings.entry(0).or_default().push(i);
        } else if i < note_count {
            let hop = hop_map.get(&included_paths[i]).copied().unwrap_or(3).min(4);
            let ring = if hop == 0 { 1 } else { hop };
            rings.entry(ring).or_default().push(i);
        } else {
            // Tag nodes sit nicely on an outer ring
            rings.entry(3).or_default().push(i);
        }
    }

    let mut ring_keys: Vec<usize> = rings.keys().copied().collect();
    ring_keys.sort();

    // Terminal aspect ratio ellipse: wider horizontally (rx ~ 1.75 * ry)
    for ring in ring_keys {
        let members = &rings[&ring];
        if ring == 0 {
            for &idx in members {
                pos[idx] = (0.0, 0.0);
            }
            continue;
        }
        let count = members.len().max(1);
        let ry = 46.0 * ring as f64;
        let rx = ry * 1.75;
        let phase = if ring % 2 == 0 {
            std::f64::consts::PI / count as f64
        } else {
            -std::f64::consts::FRAC_PI_2
        };
        for (k, &idx) in members.iter().enumerate() {
            let angle = phase + (k as f64 / count as f64) * std::f64::consts::TAU;
            pos[idx] = (rx * angle.cos(), ry * angle.sin());
        }
    }

    pos
}

fn layout_force_directed(
    n: usize,
    center_idx: Option<usize>,
    local_mode: bool,
    included_paths: &[String],
    hop_map: &HashMap<String, usize>,
    edges: &[GraphEdge],
) -> Vec<(f64, f64)> {
    // Aspect-ratio aware initial ellipse placement (wide X, comfortable Y)
    let mut pos: Vec<(f64, f64)> = Vec::with_capacity(n);
    let aspect_x = 1.65;

    for i in 0..n {
        if center_idx == Some(i) {
            pos.push((0.0, 0.0));
        } else {
            let angle = (i as f64) * 2.399963229728653; // Golden angle
            let hop = if i < included_paths.len() {
                *hop_map.get(&included_paths[i]).unwrap_or(&2) as f64
            } else {
                2.2
            };
            let base_r = if local_mode {
                48.0 * hop.max(1.0)
            } else {
                34.0 * ((i + 1) as f64).sqrt()
            };
            pos.push((base_r * aspect_x * angle.cos(), base_r * angle.sin()));
        }
    }

    if n <= 1 {
        return pos;
    }

    // Fruchterman-Reingold tuned for crisp terminal readability
    let k_ideal = (52.0 + (n as f64).sqrt() * 8.0).min(110.0);
    let mut temp = 36.0;

    for _iter in 0..110 {
        let mut disp = vec![(0.0f64, 0.0f64); n];

        // Repulsion (with extra horizontal repulsion to give text labels breathing room!)
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = (pos[i].0 - pos[j].0) / aspect_x;
                let dy = pos[i].1 - pos[j].1;
                let dist = (dx * dx + dy * dy).sqrt().max(1.5);
                let force = (k_ideal * k_ideal) / dist;
                let fx = (dx / dist) * force * aspect_x;
                let fy = (dy / dist) * force;
                disp[i].0 += fx;
                disp[i].1 += fy;
                disp[j].0 -= fx;
                disp[j].1 -= fy;
            }
        }

        // Spring attraction along edges
        for edge in edges {
            let i = edge.from_idx;
            let j = edge.to_idx;
            let dx = (pos[i].0 - pos[j].0) / aspect_x;
            let dy = pos[i].1 - pos[j].1;
            let dist = (dx * dx + dy * dy).sqrt().max(1.5);
            let weight = if edge.is_tag_edge { 0.55 } else { 1.0 };
            let force = ((dist * dist) / k_ideal) * weight;
            let fx = (dx / dist) * force * aspect_x;
            let fy = (dy / dist) * force;
            disp[i].0 -= fx;
            disp[i].1 -= fy;
            disp[j].0 += fx;
            disp[j].1 += fy;
        }

        // Gentle center gravity + displacement clamping
        for i in 0..n {
            if center_idx == Some(i) && local_mode {
                pos[i] = (0.0, 0.0);
                continue;
            }
            disp[i].0 -= pos[i].0 * 0.045;
            disp[i].1 -= pos[i].1 * 0.06;

            let d_len = (disp[i].0 * disp[i].0 + disp[i].1 * disp[i].1)
                .sqrt()
                .max(0.001);
            let step = d_len.min(temp);
            pos[i].0 += (disp[i].0 / d_len) * step;
            pos[i].1 += (disp[i].1 / d_len) * step;
        }

        temp *= 0.955;
    }

    // Post-relaxation minimum separation pass so two nodes never sit on the same row/col
    let min_dx = 46.0;
    let min_dy = 22.0;
    for _pass in 0..12 {
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = pos[i].0 - pos[j].0;
                let dy = pos[i].1 - pos[j].1;
                if dx.abs() < min_dx && dy.abs() < min_dy {
                    let push_x = if dx >= 0.0 { 4.0 } else { -4.0 };
                    let push_y = if dy >= 0.0 { 2.5 } else { -2.5 };
                    if !(center_idx == Some(i) && local_mode) {
                        pos[i].0 += push_x;
                        pos[i].1 += push_y;
                    }
                    if !(center_idx == Some(j) && local_mode) {
                        pos[j].0 -= push_x;
                        pos[j].1 -= push_y;
                    }
                }
            }
        }
    }

    pos
}
