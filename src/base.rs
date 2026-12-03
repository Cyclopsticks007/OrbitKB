use anyhow::Result;
use std::collections::{BTreeMap, HashMap};

use crate::vault::{FileKind, NoteRecord, VaultFile, VaultIndex};
use crate::yaml::{YamlValue, format_number, parse_yaml};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseViewKind {
    Table,
    Cards,
    Kanban,
    List,
}

impl BaseViewKind {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "cards" | "card" | "gallery" => BaseViewKind::Cards,
            "kanban" | "board" => BaseViewKind::Kanban,
            "list" => BaseViewKind::List,
            _ => BaseViewKind::Table,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BaseViewKind::Table => "Table",
            BaseViewKind::Cards => "Cards",
            BaseViewKind::Kanban => "Kanban",
            BaseViewKind::List => "List",
        }
    }

    pub fn next(self) -> Self {
        match self {
            BaseViewKind::Table => BaseViewKind::Cards,
            BaseViewKind::Cards => BaseViewKind::Kanban,
            BaseViewKind::Kanban => BaseViewKind::List,
            BaseViewKind::List => BaseViewKind::Table,
        }
    }
}

#[derive(Debug, Clone)]
pub enum FilterNode {
    And(Vec<FilterNode>),
    Or(Vec<FilterNode>),
    Not(Vec<FilterNode>),
    Expr(String),
}

#[derive(Debug, Clone)]
pub struct GroupBySpec {
    pub property: String,
    pub descending: bool,
}

#[derive(Debug, Clone)]
pub struct BaseViewSpec {
    pub name: String,
    pub kind: BaseViewKind,
    pub limit: Option<usize>,
    pub group_by: Option<GroupBySpec>,
    pub filters: Option<FilterNode>,
    pub order: Vec<String>,
    pub summaries: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct BaseSpec {
    pub global_filters: Option<FilterNode>,
    pub formulas: Vec<(String, String)>,
    pub display_names: HashMap<String, String>,
    pub custom_summaries: HashMap<String, String>,
    pub views: Vec<BaseViewSpec>,
}

#[derive(Debug, Clone)]
pub struct EvaluatedRow {
    pub rel_path: String,
    pub title: String,
    pub group_key: String,
    pub cells: Vec<String>,
    pub raw_values: HashMap<String, EvalVal>,
}

#[derive(Debug, Clone)]
pub struct EvaluatedBaseView {
    pub view_name: String,
    pub kind: BaseViewKind,
    pub columns: Vec<String>,
    pub headers: Vec<String>,
    pub rows: Vec<EvaluatedRow>,
    pub groups: Vec<(String, Vec<usize>)>,
    pub summary_row: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EvalVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<String>),
}

impl EvalVal {
    pub fn to_text(&self) -> String {
        match self {
            EvalVal::Null => String::new(),
            EvalVal::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            EvalVal::Num(n) => format_number(*n),
            EvalVal::Str(s) => s.clone(),
            EvalVal::List(items) => items.join(", "),
        }
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            EvalVal::Num(n) => Some(*n),
            EvalVal::Str(s) => s.trim().parse::<f64>().ok(),
            EvalVal::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            EvalVal::Null => false,
            EvalVal::Bool(b) => *b,
            EvalVal::Num(n) => *n != 0.0 && !n.is_nan(),
            EvalVal::Str(s) => !s.trim().is_empty() && s != "false",
            EvalVal::List(l) => !l.is_empty(),
        }
    }
}

pub fn parse_base_yaml(yaml_str: &str) -> Result<BaseSpec> {
    let root = parse_yaml(yaml_str)?;
    let global_filters = root.get("filters").and_then(parse_filter_node);

    let mut formulas = Vec::new();
    if let Some(fmap) = root.get("formulas").and_then(|v| v.as_mapping()) {
        for (k, v) in fmap {
            formulas.push((k.clone(), v.to_display_string()));
        }
    }

    let mut display_names = HashMap::new();
    if let Some(pmap) = root.get("properties").and_then(|v| v.as_mapping()) {
        for (prop_key, prop_cfg) in pmap {
            if let Some(dn) = prop_cfg
                .get("displayName")
                .or_else(|| prop_cfg.get("name"))
                .and_then(|v| v.as_str())
            {
                display_names.insert(prop_key.clone(), dn.to_string());
            }
        }
    }

    let mut custom_summaries = HashMap::new();
    if let Some(smap) = root.get("summaries").and_then(|v| v.as_mapping()) {
        for (k, v) in smap {
            custom_summaries.insert(k.clone(), v.to_display_string());
        }
    }

    let mut views = Vec::new();
    if let Some(vseq) = root.get("views").and_then(|v| v.as_sequence()) {
        for (idx, item) in vseq.iter().enumerate() {
            let kind = item
                .get("type")
                .and_then(|v| v.as_str())
                .map(BaseViewKind::from_str)
                .unwrap_or(BaseViewKind::Table);
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("View {}", idx + 1));
            let limit = item
                .get("limit")
                .and_then(|v| v.as_f64())
                .map(|n| n.max(0.0) as usize);

            let group_by = item.get("groupBy").and_then(|gb| match gb {
                YamlValue::String(prop) => Some(GroupBySpec {
                    property: prop.clone(),
                    descending: false,
                }),
                YamlValue::Mapping(_) => {
                    let prop = gb.get("property")?.as_str()?.to_string();
                    let descending = gb
                        .get("direction")
                        .and_then(|d| d.as_str())
                        .is_some_and(|d| d.eq_ignore_ascii_case("DESC"));
                    Some(GroupBySpec {
                        property: prop,
                        descending,
                    })
                }
                _ => None,
            });

            let filters = item.get("filters").and_then(parse_filter_node);
            let order = item
                .get("order")
                .map(|v| v.to_string_list())
                .unwrap_or_default();

            let mut summaries = Vec::new();
            if let Some(smap) = item.get("summaries").and_then(|v| v.as_mapping()) {
                for (col, fn_name) in smap {
                    summaries.push((col.clone(), fn_name.to_display_string()));
                }
            }

            views.push(BaseViewSpec {
                name,
                kind,
                limit,
                group_by,
                filters,
                order,
                summaries,
            });
        }
    }

    if views.is_empty() {
        views.push(BaseViewSpec {
            name: "All Notes".to_string(),
            kind: BaseViewKind::Table,
            limit: None,
            group_by: None,
            filters: None,
            order: Vec::new(),
            summaries: Vec::new(),
        });
    }

    Ok(BaseSpec {
        global_filters,
        formulas,
        display_names,
        custom_summaries,
        views,
    })
}

fn parse_filter_node(val: &YamlValue) -> Option<FilterNode> {
    match val {
        YamlValue::String(s) => Some(FilterNode::Expr(s.clone())),
        YamlValue::Sequence(seq) => {
            let children: Vec<FilterNode> = seq.iter().filter_map(parse_filter_node).collect();
            Some(FilterNode::And(children))
        }
        YamlValue::Mapping(entries) => {
            let mut branches = Vec::new();
            for (k, v) in entries {
                match k.to_ascii_lowercase().as_str() {
                    "and" => {
                        let list = match v {
                            YamlValue::Sequence(s) => s.iter().filter_map(parse_filter_node).collect(),
                            other => parse_filter_node(other).into_iter().collect(),
                        };
                        branches.push(FilterNode::And(list));
                    }
                    "or" => {
                        let list = match v {
                            YamlValue::Sequence(s) => s.iter().filter_map(parse_filter_node).collect(),
                            other => parse_filter_node(other).into_iter().collect(),
                        };
                        branches.push(FilterNode::Or(list));
                    }
                    "not" => {
                        let list = match v {
                            YamlValue::Sequence(s) => s.iter().filter_map(parse_filter_node).collect(),
                            other => parse_filter_node(other).into_iter().collect(),
                        };
                        branches.push(FilterNode::Not(list));
                    }
                    prop => {
                        branches.push(FilterNode::Expr(format!(
                            "{} == \"{}\"",
                            prop,
                            v.to_display_string()
                        )));
                    }
                }
            }
            if branches.len() == 1 {
                branches.pop()
            } else {
                Some(FilterNode::And(branches))
            }
        }
        _ => None,
    }
}

pub fn evaluate_base_view(
    spec: &BaseSpec,
    view_idx: usize,
    override_kind: Option<BaseViewKind>,
    vault: &VaultIndex,
) -> EvaluatedBaseView {
    let view = spec
        .views
        .get(view_idx)
        .unwrap_or(&spec.views[0]);
    let kind = override_kind.unwrap_or(view.kind);

    // Evaluate over Markdown notes by default (unless filter explicitly queries another `file.ext`)
    let mentions_ext = filter_mentions_ext(&spec.global_filters) || filter_mentions_ext(&view.filters);

    let mut candidate_rows: Vec<(VaultFile, Option<&NoteRecord>, HashMap<String, EvalVal>)> = Vec::new();

    for vf in &vault.files {
        if !mentions_ext && vf.kind != FileKind::Markdown {
            continue;
        }
        let note = vault.notes.get(&vf.rel_path);
        let mut ctx = build_eval_context(vf, note, vault);

        // Compute formulas in order so later formulas can reference earlier ones!
        for (fname, fexpr) in &spec.formulas {
            let val = eval_expression(fexpr, &ctx, vf, note, vault);
            ctx.insert(format!("formula.{}", fname), val.clone());
            ctx.entry(fname.clone()).or_insert(val);
        }

        if let Some(gf) = &spec.global_filters {
            if !eval_filter(gf, &ctx, vf, note, vault) {
                continue;
            }
        }
        if let Some(vf_filter) = &view.filters {
            if !eval_filter(vf_filter, &ctx, vf, note, vault) {
                continue;
            }
        }

        candidate_rows.push((vf.clone(), note, ctx));
    }

    // Determine columns
    let columns = if !view.order.is_empty() {
        view.order.clone()
    } else {
        auto_discover_columns(&candidate_rows, &spec.formulas)
    };

    let headers: Vec<String> = columns
        .iter()
        .map(|col| {
            spec.display_names
                .get(col)
                .or_else(|| {
                    col.strip_prefix("note.")
                        .and_then(|short| spec.display_names.get(short))
                })
                .cloned()
                .unwrap_or_else(|| prettify_col_header(col))
        })
        .collect();

    // Sort by groupBy if present, else by first column
    if let Some(gb) = &view.group_by {
        candidate_rows.sort_by(|a, b| {
            let va = lookup_val(&gb.property, &a.2).to_text();
            let vb = lookup_val(&gb.property, &b.2).to_text();
            let ord = compare_smart(&va, &vb);
            if gb.descending { ord.reverse() } else { ord }
        });
    } else if let Some(first_col) = columns.first() {
        candidate_rows.sort_by(|a, b| {
            let va = lookup_val(first_col, &a.2).to_text();
            let vb = lookup_val(first_col, &b.2).to_text();
            compare_smart(&va, &vb)
        });
    }

    if let Some(limit) = view.limit {
        candidate_rows.truncate(limit);
    }

    let group_prop = view
        .group_by
        .as_ref()
        .map(|g| g.property.as_str())
        .or_else(|| {
            if kind == BaseViewKind::Kanban {
                Some("status")
            } else {
                None
            }
        });

    let mut rows = Vec::with_capacity(candidate_rows.len());
    let mut group_map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut group_order: Vec<String> = Vec::new();

    for (vf, note, ctx) in candidate_rows {
        let idx = rows.len();
        let title = note
            .map(|n| n.display_title().to_string())
            .unwrap_or_else(|| vf.stem.clone());
        let group_key = if let Some(gp) = group_prop {
            let g = lookup_val(gp, &ctx).to_text();
            if g.trim().is_empty() {
                "Uncategorized".to_string()
            } else {
                g
            }
        } else {
            "All".to_string()
        };

        if !group_map.contains_key(&group_key) {
            group_order.push(group_key.clone());
        }
        group_map.entry(group_key.clone()).or_default().push(idx);

        let cells = columns
            .iter()
            .map(|col| lookup_val(col, &ctx).to_text())
            .collect();

        rows.push(EvaluatedRow {
            rel_path: vf.rel_path,
            title,
            group_key,
            cells,
            raw_values: ctx,
        });
    }

    let groups: Vec<(String, Vec<usize>)> = group_order
        .into_iter()
        .filter_map(|k| group_map.remove(&k).map(|v| (k, v)))
        .collect();

    // Compute summaries if requested
    let summary_row = if !view.summaries.is_empty() && !rows.is_empty() {
        let mut srow = vec![String::new(); columns.len()];
        for (col_key, summary_fn) in &view.summaries {
            if let Some(col_idx) = columns.iter().position(|c| {
                c == col_key || c.strip_prefix("note.") == Some(col_key.as_str())
            }) {
                let expr = spec
                    .custom_summaries
                    .get(summary_fn)
                    .map(|s| s.as_str())
                    .unwrap_or(summary_fn.as_str());
                let vals: Vec<&EvalVal> = rows
                    .iter()
                    .map(|r| lookup_val_ref(&columns[col_idx], &r.raw_values))
                    .collect();
                srow[col_idx] = compute_summary(expr, &vals);
            }
        }
        if srow[0].is_empty() {
            srow[0] = format!("Σ ({} rows)", rows.len());
        }
        Some(srow)
    } else {
        None
    };

    EvaluatedBaseView {
        view_name: view.name.clone(),
        kind,
        columns,
        headers,
        rows,
        groups,
        summary_row,
    }
}

fn filter_mentions_ext(f: &Option<FilterNode>) -> bool {
    match f {
        None => false,
        Some(FilterNode::Expr(s)) => s.contains("file.ext"),
        Some(FilterNode::And(v) | FilterNode::Or(v) | FilterNode::Not(v)) => {
            v.iter().any(|child| filter_mentions_ext(&Some(child.clone())))
        }
    }
}

fn build_eval_context(
    vf: &VaultFile,
    note: Option<&NoteRecord>,
    vault: &VaultIndex,
) -> HashMap<String, EvalVal> {
    let mut ctx = HashMap::new();
    ctx.insert("file.name".to_string(), EvalVal::Str(vf.stem.clone()));
    ctx.insert("file.basename".to_string(), EvalVal::Str(vf.stem.clone()));
    ctx.insert("file.filename".to_string(), EvalVal::Str(vf.name.clone()));
    ctx.insert("file.path".to_string(), EvalVal::Str(vf.rel_path.clone()));
    ctx.insert("file.folder".to_string(), EvalVal::Str(vf.folder.clone()));
    ctx.insert("file.ext".to_string(), EvalVal::Str(vf.ext.clone()));
    ctx.insert("file.size".to_string(), EvalVal::Num(vf.size_bytes as f64));
    ctx.insert(
        "file.mtime".to_string(),
        EvalVal::Str(vf.modified.format("%Y-%m-%d %H:%M").to_string()),
    );
    ctx.insert(
        "file.ctime".to_string(),
        EvalVal::Str(vf.created.format("%Y-%m-%d").to_string()),
    );

    let backlink_count = vault
        .backlinks
        .get(&vf.rel_path)
        .map(|b| b.len())
        .unwrap_or(0);
    ctx.insert("file.backlinks".to_string(), EvalVal::Num(backlink_count as f64));

    if let Some(n) = note {
        ctx.insert("file.tags".to_string(), EvalVal::List(n.tags.clone()));
        ctx.insert("tags".to_string(), EvalVal::List(n.tags.clone()));
        ctx.insert("file.words".to_string(), EvalVal::Num(n.word_count as f64));
        ctx.insert(
            "file.links".to_string(),
            EvalVal::Num(n.wikilinks.len() as f64),
        );

        if let Some(fm) = &n.frontmatter {
            if let Some(entries) = fm.as_mapping() {
                for (k, v) in entries {
                    let ev = yaml_to_eval(v);
                    ctx.insert(format!("note.{}", k), ev.clone());
                    ctx.insert(k.clone(), ev);
                }
            }
        }
    }

    ctx
}

fn yaml_to_eval(v: &YamlValue) -> EvalVal {
    match v {
        YamlValue::Null => EvalVal::Null,
        YamlValue::Bool(b) => EvalVal::Bool(*b),
        YamlValue::Number(n) => EvalVal::Num(*n),
        YamlValue::String(s) => EvalVal::Str(s.clone()),
        YamlValue::Sequence(seq) => {
            EvalVal::List(seq.iter().map(|i| i.to_display_string()).collect())
        }
        YamlValue::Mapping(_) => EvalVal::Str(v.to_display_string()),
    }
}

fn lookup_val(key: &str, ctx: &HashMap<String, EvalVal>) -> EvalVal {
    lookup_val_ref(key, ctx).clone()
}

static NULL_EVAL: EvalVal = EvalVal::Null;

fn lookup_val_ref<'a>(key: &str, ctx: &'a HashMap<String, EvalVal>) -> &'a EvalVal {
    let k = key.trim();
    if let Some(v) = ctx.get(k) {
        return v;
    }
    if let Some(short) = k.strip_prefix("note.") {
        if let Some(v) = ctx.get(short) {
            return v;
        }
    } else if let Some(v) = ctx.get(&format!("note.{}", k)) {
        return v;
    }
    &NULL_EVAL
}

fn eval_filter(
    node: &FilterNode,
    ctx: &HashMap<String, EvalVal>,
    vf: &VaultFile,
    note: Option<&NoteRecord>,
    vault: &VaultIndex,
) -> bool {
    match node {
        FilterNode::And(items) => items.iter().all(|n| eval_filter(n, ctx, vf, note, vault)),
        FilterNode::Or(items) => items.iter().any(|n| eval_filter(n, ctx, vf, note, vault)),
        FilterNode::Not(items) => !items.iter().any(|n| eval_filter(n, ctx, vf, note, vault)),
        FilterNode::Expr(expr) => eval_expression(expr, ctx, vf, note, vault).is_truthy(),
    }
}

/// Evaluate an Obsidian Bases expression (supports `if(c, a, b)`, logical `&&`/`||`/`!`,
/// comparisons `==`, `!=`, `>=`, `<=`, `>`, `<`, built-in functions `file.hasTag(...)`,
/// `file.hasLink(...)`, `file.inFolder(...)`, arithmetic `+ - * /`, and `.toFixed(n)` / `.round(n)`).
pub fn eval_expression(
    expr: &str,
    ctx: &HashMap<String, EvalVal>,
    vf: &VaultFile,
    note: Option<&NoteRecord>,
    vault: &VaultIndex,
) -> EvalVal {
    let s = strip_outer_parens(expr.trim());
    if s.is_empty() {
        return EvalVal::Null;
    }

    // `if(cond, then_val, else_val)`
    if let Some(inner) = s.strip_prefix("if(").and_then(|r| r.strip_suffix(')')) {
        let args = split_top_level_args(inner);
        if args.len() >= 2 {
            let cond = eval_expression(args[0], ctx, vf, note, vault).is_truthy();
            if cond {
                return eval_expression(args[1], ctx, vf, note, vault);
            } else if args.len() >= 3 {
                return eval_expression(args[2], ctx, vf, note, vault);
            } else {
                return EvalVal::Null;
            }
        }
    }

    // Logical OR `||`
    if let Some((l, r)) = split_top_level_op(s, "||") {
        return EvalVal::Bool(
            eval_expression(l, ctx, vf, note, vault).is_truthy()
                || eval_expression(r, ctx, vf, note, vault).is_truthy(),
        );
    }

    // Logical AND `&&`
    if let Some((l, r)) = split_top_level_op(s, "&&") {
        return EvalVal::Bool(
            eval_expression(l, ctx, vf, note, vault).is_truthy()
                && eval_expression(r, ctx, vf, note, vault).is_truthy(),
        );
    }

    // Unary `!`
    if let Some(rest) = s.strip_prefix('!') {
        if !rest.starts_with('=') {
            return EvalVal::Bool(!eval_expression(rest, ctx, vf, note, vault).is_truthy());
        }
    }

    // Comparison operators
    for op in ["==", "!=", ">=", "<=", ">", "<"] {
        if let Some((l, r)) = split_top_level_op(s, op) {
            let lv = eval_expression(l, ctx, vf, note, vault);
            let rv = eval_expression(r, ctx, vf, note, vault);
            let res = match (lv.as_num(), rv.as_num()) {
                (Some(a), Some(b)) => match op {
                    "==" => (a - b).abs() < 1e-9,
                    "!=" => (a - b).abs() >= 1e-9,
                    ">=" => a >= b,
                    "<=" => a <= b,
                    ">" => a > b,
                    "<" => a < b,
                    _ => false,
                },
                _ => {
                    let a = lv.to_text().to_ascii_lowercase();
                    let b = rv.to_text().to_ascii_lowercase();
                    match op {
                        "==" => a == b,
                        "!=" => a != b,
                        ">=" => a >= b,
                        "<=" => a <= b,
                        ">" => a > b,
                        "<" => a < b,
                        _ => false,
                    }
                }
            };
            return EvalVal::Bool(res);
        }
    }

    // Addition / string concatenation `+` and subtraction `-`
    if let Some((l, r)) = split_top_level_add_sub(s, '+') {
        let lv = eval_expression(l, ctx, vf, note, vault);
        let rv = eval_expression(r, ctx, vf, note, vault);
        if let (Some(a), Some(b)) = (lv.as_num(), rv.as_num()) {
            // Only numeric if neither side was explicitly quoted string literal
            if !is_quoted_literal(l) && !is_quoted_literal(r) {
                return EvalVal::Num(a + b);
            }
        }
        return EvalVal::Str(format!("{}{}", lv.to_text(), rv.to_text()));
    }
    if let Some((l, r)) = split_top_level_add_sub(s, '-') {
        let lv = eval_expression(l, ctx, vf, note, vault);
        let rv = eval_expression(r, ctx, vf, note, vault);
        if let (Some(a), Some(b)) = (lv.as_num(), rv.as_num()) {
            return EvalVal::Num(a - b);
        }
    }

    // Multiplication / Division `*`, `/`
    if let Some((l, r)) = split_top_level_op(s, "*") {
        let lv = eval_expression(l, ctx, vf, note, vault);
        let rv = eval_expression(r, ctx, vf, note, vault);
        if let (Some(a), Some(b)) = (lv.as_num(), rv.as_num()) {
            return EvalVal::Num(a * b);
        }
    }
    if let Some((l, r)) = split_top_level_op(s, "/") {
        let lv = eval_expression(l, ctx, vf, note, vault);
        let rv = eval_expression(r, ctx, vf, note, vault);
        if let (Some(a), Some(b)) = (lv.as_num(), rv.as_num()) {
            if b.abs() > 1e-12 {
                return EvalVal::Num(a / b);
            } else {
                return EvalVal::Null;
            }
        }
    }

    // Built-in Obsidian `file.*` predicates
    if let Some(arg) = extract_fn_arg(s, "file.hasTag") {
        let tag = unquote_arg(arg);
        let ok = note.is_some_and(|n| n.has_tag(&tag));
        return EvalVal::Bool(ok);
    }
    if let Some(arg) = extract_fn_arg(s, "file.inFolder") {
        let folder = unquote_arg(arg).trim_matches('/').to_ascii_lowercase();
        let f_lower = vf.folder.to_ascii_lowercase();
        let ok = f_lower == folder || f_lower.starts_with(&format!("{}/", folder));
        return EvalVal::Bool(ok);
    }
    if let Some(arg) = extract_fn_arg(s, "file.hasLink") {
        let target = unquote_arg(arg);
        let resolved_query = vault
            .resolve_link_target(&target)
            .unwrap_or_else(|| target.clone());
        let ok = note.is_some_and(|n| {
            n.wikilinks.iter().any(|wl| {
                wl.target.eq_ignore_ascii_case(&target)
                    || vault
                        .resolve_link_target(&wl.target)
                        .is_some_and(|r| r.eq_ignore_ascii_case(&resolved_query))
            })
        });
        return EvalVal::Bool(ok);
    }
    if let Some(arg) = extract_fn_arg(s, "file.hasProperty") {
        let prop = unquote_arg(arg);
        let v = lookup_val_ref(&prop, ctx);
        return EvalVal::Bool(*v != EvalVal::Null);
    }
    if let Some(arg) = extract_fn_arg(s, "empty") {
        let v = eval_expression(arg, ctx, vf, note, vault);
        return EvalVal::Bool(v.to_text().trim().is_empty());
    }
    if let Some(inner) = s.strip_prefix("contains(").and_then(|r| r.strip_suffix(')')) {
        let args = split_top_level_args(inner);
        if args.len() == 2 {
            let hay = eval_expression(args[0], ctx, vf, note, vault)
                .to_text()
                .to_ascii_lowercase();
            let needle = eval_expression(args[1], ctx, vf, note, vault)
                .to_text()
                .to_ascii_lowercase();
            return EvalVal::Bool(hay.contains(&needle));
        }
    }

    // Method suffixes: `.toFixed(n)`, `.round(n)`, `.lower()`, `.upper()`, `.contains(...)`
    if let Some((receiver, method_call)) = split_method_suffix(s) {
        let base_val = eval_expression(receiver, ctx, vf, note, vault);
        if let Some(arg) = extract_fn_arg(method_call, "toFixed") {
            let digits = arg.trim().parse::<usize>().unwrap_or(2).min(8);
            if let Some(num) = base_val.as_num() {
                return EvalVal::Str(format!("{:.*}", digits, num));
            }
            return EvalVal::Null;
        }
        if let Some(arg) = extract_fn_arg(method_call, "round") {
            let digits = arg.trim().parse::<i32>().unwrap_or(0).clamp(0, 8);
            if let Some(num) = base_val.as_num() {
                let factor = 10f64.powi(digits);
                return EvalVal::Num((num * factor).round() / factor);
            }
            return EvalVal::Null;
        }
        if method_call == "lower()" || method_call == "toLowerCase()" {
            return EvalVal::Str(base_val.to_text().to_lowercase());
        }
        if method_call == "upper()" || method_call == "toUpperCase()" {
            return EvalVal::Str(base_val.to_text().to_uppercase());
        }
        if method_call == "length" {
            return EvalVal::Num(base_val.to_text().chars().count() as f64);
        }
        if let Some(arg) = extract_fn_arg(method_call, "contains") {
            let needle = unquote_arg(arg).to_ascii_lowercase();
            return EvalVal::Bool(base_val.to_text().to_ascii_lowercase().contains(&needle));
        }
    }

    // Literals
    if is_quoted_literal(s) {
        return EvalVal::Str(unquote_arg(s));
    }
    if s.eq_ignore_ascii_case("true") {
        return EvalVal::Bool(true);
    }
    if s.eq_ignore_ascii_case("false") {
        return EvalVal::Bool(false);
    }
    if let Ok(n) = s.parse::<f64>() {
        return EvalVal::Num(n);
    }

    // Property lookup
    lookup_val(s, ctx)
}

fn compute_summary(summary_spec: &str, vals: &[&EvalVal]) -> String {
    let spec_lower = summary_spec.trim().to_ascii_lowercase();
    let nums: Vec<f64> = vals.iter().filter_map(|v| v.as_num()).collect();
    let filled: Vec<String> = vals
        .iter()
        .map(|v| v.to_text())
        .filter(|s| !s.trim().is_empty())
        .collect();

    if spec_lower == "average" || spec_lower == "mean" || spec_lower.contains("values.mean()") {
        if nums.is_empty() {
            return "-".to_string();
        }
        let avg = nums.iter().sum::<f64>() / nums.len() as f64;
        return format!("Avg {}", format_number((avg * 100.0).round() / 100.0));
    }
    if spec_lower == "sum" || spec_lower.contains("values.sum()") {
        let sum: f64 = nums.iter().sum();
        return format!("Sum {}", format_number((sum * 100.0).round() / 100.0));
    }
    if spec_lower == "min" {
        return nums
            .iter()
            .copied()
            .reduce(f64::min)
            .map(|v| format!("Min {}", format_number(v)))
            .unwrap_or_else(|| "-".to_string());
    }
    if spec_lower == "max" {
        return nums
            .iter()
            .copied()
            .reduce(f64::max)
            .map(|v| format!("Max {}", format_number(v)))
            .unwrap_or_else(|| "-".to_string());
    }
    if spec_lower == "count" || spec_lower.contains("values.count()") {
        return format!("Count {}", vals.len());
    }
    if spec_lower == "filled" {
        return format!("Filled {}", filled.len());
    }
    if spec_lower == "empty" {
        return format!("Empty {}", vals.len().saturating_sub(filled.len()));
    }
    if spec_lower == "unique" {
        let mut uniq = filled;
        uniq.sort();
        uniq.dedup();
        return format!("Unique {}", uniq.len());
    }
    format!("{}", vals.len())
}

fn auto_discover_columns(
    rows: &[(VaultFile, Option<&NoteRecord>, HashMap<String, EvalVal>)],
    formulas: &[(String, String)],
) -> Vec<String> {
    let mut cols = vec!["file.name".to_string()];
    let mut freq: BTreeMap<String, usize> = BTreeMap::new();

    for (_, note, _) in rows {
        if let Some(n) = note {
            if let Some(fm) = &n.frontmatter {
                if let Some(entries) = fm.as_mapping() {
                    for (k, _) in entries {
                        if !matches!(k.as_str(), "aliases" | "alias" | "cssclasses") {
                            *freq.entry(k.clone()).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
    }

    let mut ranked: Vec<(String, usize)> = freq.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (k, _) in ranked.into_iter().take(4) {
        cols.push(k);
    }

    for (fname, _) in formulas {
        cols.push(format!("formula.{}", fname));
    }

    if cols.len() == 1 {
        cols.push("file.folder".to_string());
        cols.push("tags".to_string());
        cols.push("file.mtime".to_string());
    }
    cols
}

fn prettify_col_header(col: &str) -> String {
    match col {
        "file.name" | "file.basename" => "Note".to_string(),
        "file.folder" => "Folder".to_string(),
        "file.ext" => "Ext".to_string(),
        "file.size" => "Size".to_string(),
        "file.mtime" => "Modified".to_string(),
        "file.ctime" => "Created".to_string(),
        "file.tags" | "tags" => "Tags".to_string(),
        "file.links" => "Outlinks".to_string(),
        "file.backlinks" => "Backlinks".to_string(),
        other => {
            let stripped = other
                .strip_prefix("note.")
                .or_else(|| other.strip_prefix("formula."))
                .unwrap_or(other);
            let mut chars = stripped.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

fn compare_smart(a: &str, b: &str) -> std::cmp::Ordering {
    if let (Ok(na), Ok(nb)) = (a.parse::<f64>(), b.parse::<f64>()) {
        return na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal);
    }
    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
}

fn strip_outer_parens(s: &str) -> &str {
    let mut cur = s;
    while cur.starts_with('(') && cur.ends_with(')') {
        let inner = &cur[1..cur.len() - 1];
        let mut depth = 0i32;
        let mut balanced = true;
        let mut in_s = false;
        let mut in_d = false;
        for ch in inner.chars() {
            match ch {
                '\'' if !in_d => in_s = !in_s,
                '"' if !in_s => in_d = !in_d,
                '(' if !in_s && !in_d => depth += 1,
                ')' if !in_s && !in_d => {
                    depth -= 1;
                    if depth < 0 {
                        balanced = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if balanced && depth == 0 {
            cur = inner.trim();
        } else {
            break;
        }
    }
    cur
}

fn split_top_level_op<'a>(s: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    let bytes = s.as_bytes();
    let op_bytes = op.as_bytes();
    let mut i = 0;
    while i + op_bytes.len() <= bytes.len() {
        match bytes[i] {
            b'\'' if !in_d => in_s = !in_s,
            b'"' if !in_s => in_d = !in_d,
            b'(' if !in_s && !in_d => depth += 1,
            b')' if !in_s && !in_d => depth -= 1,
            _ if !in_s && !in_d && depth == 0 => {
                if &bytes[i..i + op_bytes.len()] == op_bytes {
                    // Avoid matching `>` inside `>=` or `<` inside `<=`
                    if (op == ">" || op == "<")
                        && i + 1 < bytes.len()
                        && bytes[i + 1] == b'='
                    {
                        i += 2;
                        continue;
                    }
                    let left = s[..i].trim();
                    let right = s[i + op_bytes.len()..].trim();
                    if !left.is_empty() && !right.is_empty() {
                        return Some((left, right));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn split_top_level_add_sub(s: &str, op: char) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    let bytes = s.as_bytes();
    let mut last_match = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\'' if !in_d => in_s = !in_s,
            b'"' if !in_s => in_d = !in_d,
            b'(' if !in_s && !in_d => depth += 1,
            b')' if !in_s && !in_d => depth -= 1,
            _ if !in_s && !in_d && depth == 0 && b == op as u8 && i > 0 => {
                // For `-`, require surrounding spaces so hyphenated identifiers `in-progress` aren't split!
                if op == '-' && !(bytes[i - 1] == b' ' && i + 1 < bytes.len() && bytes[i + 1] == b' ') {
                    continue;
                }
                last_match = Some(i);
            }
            _ => {}
        }
    }
    if let Some(idx) = last_match {
        let l = s[..idx].trim();
        let r = s[idx + 1..].trim();
        if !l.is_empty() && !r.is_empty() {
            return Some((l, r));
        }
    }
    None
}

fn split_top_level_args(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '\'' if !in_d => in_s = !in_s,
            '"' if !in_s => in_d = !in_d,
            '(' if !in_s && !in_d => depth += 1,
            ')' if !in_s && !in_d => depth -= 1,
            ',' if !in_s && !in_d && depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn extract_fn_arg<'a>(s: &'a str, fn_name: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(fn_name)?.trim_start();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    Some(inner.trim())
}

fn split_method_suffix(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut in_s = false;
    let mut in_d = false;
    let mut last_dot = None;
    for (i, ch) in s.char_indices() {
        match ch {
            '\'' if !in_d => in_s = !in_s,
            '"' if !in_s => in_d = !in_d,
            '(' if !in_s && !in_d => depth += 1,
            ')' if !in_s && !in_d => depth -= 1,
            '.' if !in_s && !in_d && depth == 0 => {
                let prefix = &s[..i];
                if prefix != "file" && prefix != "note" && prefix != "formula" && prefix != "values"
                {
                    // Avoid splitting numeric decimal like `2.5`
                    let after = &s[i + 1..];
                    if after.chars().next().is_some_and(|c| c.is_alphabetic()) {
                        last_dot = Some(i);
                    }
                }
            }
            _ => {}
        }
    }
    let idx = last_dot?;
    Some((s[..idx].trim(), s[idx + 1..].trim()))
}

fn is_quoted_literal(s: &str) -> bool {
    let t = s.trim();
    (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
}

fn unquote_arg(s: &str) -> String {
    let t = s.trim();
    if is_quoted_literal(t) {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn evaluates_obsidian_base_filters_formulas_and_summaries() {
        let tmp = std::env::temp_dir().join(format!("orbit_base_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("Projects")).unwrap();

        fs::write(
            tmp.join("Projects/Alpha.md"),
            "---\ntags: [project]\nstatus: active\nbudget: 1200\nmonths: 4\n---\n# Alpha\n",
        )
        .unwrap();
        fs::write(
            tmp.join("Projects/Beta.md"),
            "---\ntags: [project]\nstatus: active\nbudget: 600\nmonths: 3\n---\n# Beta\n",
        )
        .unwrap();
        fs::write(
            tmp.join("Projects/Old.md"),
            "---\ntags: [project]\nstatus: done\nbudget: 500\nmonths: 5\n---\n# Old\n",
        )
        .unwrap();

        let vault = VaultIndex::scan(&tmp).unwrap();
        let base_yaml = r#"
filters:
  and:
    - file.hasTag("project")
    - 'status != "done"'

formulas:
  monthly: "(budget / months).toFixed(2)"

properties:
  formula.monthly:
    displayName: "Burn / Mo"

views:
  - type: table
    name: "Active"
    order:
      - file.name
      - status
      - budget
      - formula.monthly
    summaries:
      budget: Sum
"#;
        let spec = parse_base_yaml(base_yaml).unwrap();
        let view = evaluate_base_view(&spec, 0, None, &vault);
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.headers[3], "Burn / Mo");
        assert_eq!(view.rows[0].cells[0], "Alpha");
        assert_eq!(view.rows[0].cells[3], "300.00");
        assert_eq!(view.rows[1].cells[0], "Beta");
        assert_eq!(view.rows[1].cells[3], "200.00");
        assert_eq!(
            view.summary_row.as_ref().unwrap()[2],
            "Sum 1800"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
