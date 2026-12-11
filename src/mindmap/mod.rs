pub mod canvas;
pub mod edit;
pub mod linkmap;
pub mod graph;
pub mod tree;

/// Visual style of the heading mind map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindStyle {
    /// Root card, color-filled main-branch pills on heavy trunks, and lightweight wrapped
    /// text for deeper ideas — no boxes around every node.
    Organic,
    /// Classic one-box-per-node cards.
    Cards,
}

impl MindStyle {
    pub fn toggle(self) -> Self {
        match self {
            MindStyle::Organic => MindStyle::Cards,
            MindStyle::Cards => MindStyle::Organic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MindStyle::Organic => "Organic",
            MindStyle::Cards => "Cards",
        }
    }
}

/// How much room labels get: the map picks the roomiest density that fits the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindDensity {
    Roomy,
    Normal,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindMapSubMode {
    HeadingTree,
    KnowledgeGraph,
    CanvasBoard,
}

impl MindMapSubMode {
    pub fn next(self) -> Self {
        match self {
            MindMapSubMode::HeadingTree => MindMapSubMode::KnowledgeGraph,
            MindMapSubMode::KnowledgeGraph => MindMapSubMode::CanvasBoard,
            MindMapSubMode::CanvasBoard => MindMapSubMode::HeadingTree,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MindMapSubMode::HeadingTree => "Heading Mind Map",
            MindMapSubMode::KnowledgeGraph => "Wikilink Graph",
            MindMapSubMode::CanvasBoard => "Obsidian .canvas",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindMapLayout {
    /// Radial when the whole map fits the panel, otherwise a left-to-right Tree.
    Auto,
    Radial,
    LeftToRight,
}

impl MindMapLayout {
    pub fn toggle(self) -> Self {
        match self {
            MindMapLayout::Auto => MindMapLayout::Radial,
            MindMapLayout::Radial => MindMapLayout::LeftToRight,
            MindMapLayout::LeftToRight => MindMapLayout::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MindMapLayout::Auto => "Auto",
            MindMapLayout::Radial => "Radial",
            MindMapLayout::LeftToRight => "Tree",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphLayoutMode {
    /// The note's neighbourhood as a mind map: backlinks left, links right, next hops unfold.
    LinkMap,
    ForceDirected,
    RadialRings,
}

impl GraphLayoutMode {
    pub fn toggle(self) -> Self {
        match self {
            GraphLayoutMode::LinkMap => GraphLayoutMode::ForceDirected,
            GraphLayoutMode::ForceDirected => GraphLayoutMode::RadialRings,
            GraphLayoutMode::RadialRings => GraphLayoutMode::LinkMap,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GraphLayoutMode::LinkMap => "Link Map",
            GraphLayoutMode::ForceDirected => "Force",
            GraphLayoutMode::RadialRings => "Radial",
        }
    }
}
