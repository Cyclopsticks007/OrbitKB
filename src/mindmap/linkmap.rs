//! Link Map: a note's neighbourhood laid out as a readable mind map instead of a hairball.
//!
//! The note sits in the center, notes that link *to* it (backlinks) branch off to the left,
//! the notes it links *to* branch off to the right — grouped by folder when there are many —
//! and every neighbour can unfold its own links (the next hop) like a mind map branch.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::mindmap::tree::{MindNodeKind, MindSide, MindTreeNode};
use crate::vault::VaultIndex;

/// Group a side by folder once it has more than this many notes (and 2+ folders).
const GROUP_THRESHOLD: usize = 7;
/// Cap on next-hop children per note so hubs stay readable.
const MAX_HOP_CHILDREN: usize = 40;

/// How a node is linked to the node it hangs off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkDir {
    /// The parent links to this note.
    Out,
    /// This note links to the parent (a backlink).
    In,
    /// Both link to each other.
    Both,
}

#[derive(Debug, Clone)]
pub struct LinkInfo {
    /// Vault path of the note/file; `None` for folder group nodes.
    pub rel_path: Option<String>,
    /// Top-level folder ("Vault root" for files at the top).
    pub folder: String,
    pub dir: LinkDir,
    pub is_note: bool,
    /// Index into [`LinkMap::folders`] (drives the branch colour).
    pub color_group: usize,
    /// Distance from the center note (0 = center).
    pub hop: usize,
}

#[derive(Debug, Clone)]
pub struct LinkMap {
    pub center: String,
    pub tree: MindTreeNode,
    /// Mind tree node id → what it stands for.
    pub info: HashMap<usize, LinkInfo>,
    /// Sorted folder names (colour legend).
    pub folders: Vec<String>,
    pub out_count: usize,
    pub in_count: usize,
    /// Distinct notes/files shown (excluding the center and folder groups).
    pub note_count: usize,
}

impl LinkMap {
    pub fn stats(&self) -> String {
        format!("{} out · {} in", self.out_count, self.in_count)
    }
}

struct Plan {
    label: String,
    kind: MindNodeKind,
    side: Option<MindSide>,
    info: LinkInfo,
    children: Vec<Plan>,
}

pub fn top_folder(rel_path: &str) -> String {
    match rel_path.split_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => "Vault root".to_string(),
    }
}

/// Display name of a vault file: note stem, or file name with its extension for other files.
pub fn file_label(vault: &VaultIndex, rel: &str) -> String {
    if let Some(n) = vault.notes.get(rel) {
        return n.stem.clone();
    }
    rel.rsplit('/').next().unwrap_or(rel).to_string()
}

fn matches_filter(vault: &VaultIndex, rel: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let note = vault.notes.get(rel);
    if let Some(tag_q) = q.strip_prefix('#') {
        return note.is_some_and(|n| {
            n.tags
                .iter()
                .any(|t| t.to_ascii_lowercase().contains(tag_q))
        });
    }
    if let Some(path_q) = q.strip_prefix("path:") {
        return rel.to_ascii_lowercase().contains(path_q);
    }
    rel.to_ascii_lowercase().contains(q)
        || note.is_some_and(|n| {
            n.display_title().to_ascii_lowercase().contains(q)
                || n.tags.iter().any(|t| t.to_ascii_lowercase().contains(q))
        })
}

/// Files a note links to (resolved, deduplicated, no self links; embeds only when they are notes).
pub fn outgoing(vault: &VaultIndex, rel: &str) -> Vec<String> {
    let Some(note) = vault.notes.get(rel) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for wl in &note.wikilinks {
        let Some(dst) = vault.resolve_link_target(&wl.target) else {
            continue;
        };
        if dst == rel || (wl.is_embed && !vault.notes.contains_key(&dst)) {
            continue;
        }
        if seen.insert(dst.clone()) {
            out.push(dst);
        }
    }
    out
}

/// Notes that link to `rel`.
pub fn incoming(vault: &VaultIndex, rel: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    vault
        .backlinks
        .get(rel)
        .map(|hits| {
            hits.iter()
                .filter(|h| h.source_rel_path != rel)
                .filter(|h| seen.insert(h.source_rel_path.clone()))
                .map(|h| h.source_rel_path.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Build the link map around `center` showing up to `hops` link steps.
pub fn build_link_map(
    vault: &VaultIndex,
    center: &str,
    hops: usize,
    filter: &str,
) -> Option<LinkMap> {
    if !vault.files.iter().any(|f| f.rel_path == center) {
        return None;
    }
    let q = filter.trim().to_ascii_lowercase();
    let hops = hops.max(1);

    let out1 = outgoing(vault, center);
    let in1 = incoming(vault, center);
    let out_set: HashSet<&String> = out1.iter().collect();
    let in_set: HashSet<&String> = in1.iter().collect();

    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(center.to_string());

    let mut right: Vec<(String, LinkDir)> = Vec::new();
    let mut left: Vec<(String, LinkDir)> = Vec::new();
    for dst in &out1 {
        if matches_filter(vault, dst, &q) && visited.insert(dst.clone()) {
            let dir = if in_set.contains(dst) {
                LinkDir::Both
            } else {
                LinkDir::Out
            };
            right.push((dst.clone(), dir));
        }
    }
    for src in &in1 {
        if !out_set.contains(src) && matches_filter(vault, src, &q) && visited.insert(src.clone()) {
            left.push((src.clone(), LinkDir::In));
        }
    }
    let by_label = |a: &(String, LinkDir), b: &(String, LinkDir)| {
        file_label(vault, &a.0)
            .to_ascii_lowercase()
            .cmp(&file_label(vault, &b.0).to_ascii_lowercase())
    };
    right.sort_by(by_label);
    left.sort_by(by_label);
    let (out_count, in_count) = (
        right.len(),
        left.len() + right.iter().filter(|(_, d)| *d == LinkDir::Both).count(),
    );

    // Next hops, breadth-first so each note appears once, as close to the center as possible.
    let mut hop_children: HashMap<String, Vec<(String, LinkDir)>> = HashMap::new();
    let mut frontier: Vec<String> = right
        .iter()
        .chain(left.iter())
        .map(|(r, _)| r.clone())
        .collect();
    for _hop in 2..=hops {
        let mut next = Vec::new();
        for parent in &frontier {
            let outs = outgoing(vault, parent);
            let ins = incoming(vault, parent);
            let mut kids: Vec<(String, LinkDir)> = Vec::new();
            for dst in outs.iter().chain(ins.iter()) {
                if kids.len() >= MAX_HOP_CHILDREN {
                    break;
                }
                if visited.contains(dst) || !matches_filter(vault, dst, &q) {
                    continue;
                }
                visited.insert(dst.clone());
                let dir = match (outs.contains(dst), ins.contains(dst)) {
                    (true, true) => LinkDir::Both,
                    (true, false) => LinkDir::Out,
                    _ => LinkDir::In,
                };
                kids.push((dst.clone(), dir));
            }
            kids.sort_by(by_label);
            next.extend(kids.iter().map(|(r, _)| r.clone()));
            if !kids.is_empty() {
                hop_children.insert(parent.clone(), kids);
            }
        }
        frontier = next;
    }

    // Folder colours, in a stable (sorted) order like the graph legend.
    let folders: Vec<String> = visited
        .iter()
        .map(|r| top_folder(r))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let color_of = |folder: &str| folders.iter().position(|f| f == folder).unwrap_or(0);

    fn note_plan(
        vault: &VaultIndex,
        rel: &str,
        dir: LinkDir,
        hop: usize,
        side: Option<MindSide>,
        hop_children: &HashMap<String, Vec<(String, LinkDir)>>,
        color_of: &dyn Fn(&str) -> usize,
    ) -> Plan {
        let folder = top_folder(rel);
        let name = file_label(vault, rel);
        // Backlinks on the left side need no marker; elsewhere show the direction.
        let label = match (dir, side == Some(MindSide::Left) && hop == 1) {
            (LinkDir::Both, _) => format!("⇄ {}", name),
            (LinkDir::In, false) => format!("↩ {}", name),
            _ => name,
        };
        let children = hop_children
            .get(rel)
            .map(|kids| {
                kids.iter()
                    .map(|(k, d)| note_plan(vault, k, *d, hop + 1, None, hop_children, color_of))
                    .collect()
            })
            .unwrap_or_default();
        Plan {
            label,
            kind: MindNodeKind::Link,
            side,
            info: LinkInfo {
                rel_path: Some(rel.to_string()),
                color_group: color_of(&folder),
                folder,
                dir,
                is_note: vault.notes.contains_key(rel),
                hop,
            },
            children,
        }
    }

    let side_plans = |items: &[(String, LinkDir)], side: MindSide| -> Vec<Plan> {
        let distinct: BTreeMap<String, Vec<&(String, LinkDir)>> =
            items.iter().fold(BTreeMap::new(), |mut acc, it| {
                acc.entry(top_folder(&it.0))
                    .or_insert_with(Vec::new)
                    .push(it);
                acc
            });
        if items.len() > GROUP_THRESHOLD && distinct.len() >= 2 {
            distinct
                .into_iter()
                .map(|(folder, members)| Plan {
                    label: format!("{} · {}", folder, members.len()),
                    kind: MindNodeKind::Heading(2),
                    side: Some(side),
                    info: LinkInfo {
                        rel_path: None,
                        color_group: color_of(&folder),
                        folder: folder.clone(),
                        dir: if side == MindSide::Left {
                            LinkDir::In
                        } else {
                            LinkDir::Out
                        },
                        is_note: false,
                        hop: 1,
                    },
                    children: members
                        .into_iter()
                        .map(|(r, d)| note_plan(vault, r, *d, 1, None, &hop_children, &color_of))
                        .collect(),
                })
                .collect()
        } else {
            items
                .iter()
                .map(|(r, d)| note_plan(vault, r, *d, 1, Some(side), &hop_children, &color_of))
                .collect()
        }
    };

    let mut children = side_plans(&right, MindSide::Right);
    children.extend(side_plans(&left, MindSide::Left));
    let center_folder = top_folder(center);
    let root_plan = Plan {
        label: file_label(vault, center),
        kind: MindNodeKind::Root,
        side: None,
        info: LinkInfo {
            rel_path: Some(center.to_string()),
            color_group: color_of(&center_folder),
            folder: center_folder,
            dir: LinkDir::Out,
            is_note: vault.notes.contains_key(center),
            hop: 0,
        },
        children,
    };

    // Number nodes in pre-order so j/k walk the map top to bottom, branch by branch.
    fn to_tree(
        plan: Plan,
        next_id: &mut usize,
        info: &mut HashMap<usize, LinkInfo>,
    ) -> MindTreeNode {
        let id = *next_id;
        *next_id += 1;
        info.insert(id, plan.info);
        let children = plan
            .children
            .into_iter()
            .map(|c| to_tree(c, next_id, info))
            .collect();
        MindTreeNode {
            id,
            label: plan.label,
            kind: plan.kind,
            source_line: 0,
            indent: 0,
            last_line: 0,
            end_line: 0,
            tasks_done: 0,
            tasks_total: 0,
            editable: false,
            side_hint: plan.side,
            children,
        }
    }
    let mut info = HashMap::new();
    let mut next_id = 0;
    let tree = to_tree(root_plan, &mut next_id, &mut info);
    let note_count = info
        .values()
        .filter(|i| i.hop > 0 && i.rel_path.is_some())
        .count();

    Some(LinkMap {
        center: center.to_string(),
        tree,
        info,
        folders,
        out_count,
        in_count,
        note_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn vault(files: &[(&str, &str)]) -> (VaultIndex, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "orbit_linkmap_{}_{}",
            std::process::id(),
            files.len()
        ));
        let _ = fs::remove_dir_all(&root);
        for (rel, body) in files {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        (VaultIndex::scan(&root).unwrap(), root)
    }

    fn labels(node: &MindTreeNode) -> Vec<String> {
        node.children.iter().map(|c| c.label.clone()).collect()
    }

    #[test]
    fn backlinks_left_links_right_next_hop_below() {
        let (v, root) = vault(&[
            ("Home.md", "# Home\n[[Alpha]] [[Beta]] [[Data.base]]\n"),
            ("Alpha.md", "# Alpha\n[[Home]] [[Gamma]]\n"),
            ("Beta.md", "# Beta\n[[Gamma]]\n"),
            ("Gamma.md", "# Gamma\n"),
            ("Fan.md", "# Fan\n[[Home]]\n"),
            ("Data.base", "views: []\n"),
        ]);
        let map = build_link_map(&v, "Home.md", 2, "").unwrap();
        let right: Vec<_> = map
            .tree
            .children
            .iter()
            .filter(|c| c.side_hint == Some(MindSide::Right))
            .collect();
        let left: Vec<_> = map
            .tree
            .children
            .iter()
            .filter(|c| c.side_hint == Some(MindSide::Left))
            .collect();
        assert_eq!(
            right.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["⇄ Alpha", "Beta", "Data.base"],
            "mutual links are marked, files keep their extension"
        );
        assert_eq!(
            left.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            ["Fan"]
        );
        assert_eq!((map.out_count, map.in_count), (3, 2));
        // Gamma is two hops away and shows up once, under the first neighbour that reaches it.
        assert_eq!(labels(right[0]), ["Gamma"]);
        assert!(right[1].children.is_empty());
        let info = &map.info[&right[0].children[0].id];
        assert_eq!((info.hop, info.dir), (2, LinkDir::Out));

        let one_hop = build_link_map(&v, "Home.md", 1, "").unwrap();
        assert!(one_hop.tree.children.iter().all(|c| c.children.is_empty()));
        let filtered = build_link_map(&v, "Home.md", 2, "alp").unwrap();
        assert_eq!(labels(&filtered.tree), ["⇄ Alpha"]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn many_links_are_grouped_by_folder() {
        let mut files: Vec<(String, String)> = Vec::new();
        let mut body = String::from("# Hub\n");
        for i in 0..5 {
            files.push((format!("Clients/C{i}.md"), "# C\n".into()));
            body.push_str(&format!("[[C{i}]] "));
        }
        for i in 0..4 {
            files.push((format!("Projects/P{i}.md"), "# P\n".into()));
            body.push_str(&format!("[[P{i}]] "));
        }
        files.push(("Hub.md".into(), body));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let (v, root) = vault(&refs);
        let map = build_link_map(&v, "Hub.md", 2, "").unwrap();
        assert_eq!(labels(&map.tree), ["Clients · 5", "Projects · 4"]);
        assert_eq!(map.tree.children[0].children.len(), 5);
        assert!(map.info[&map.tree.children[0].id].rel_path.is_none());
        assert_eq!(map.note_count, 9);
        let _ = fs::remove_dir_all(root);
    }
}
