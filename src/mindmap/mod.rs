pub mod canvas;
pub mod graph;
pub mod tree;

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
    Radial,
    LeftToRight,
}

impl MindMapLayout {
    pub fn toggle(self) -> Self {
        match self {
            MindMapLayout::Radial => MindMapLayout::LeftToRight,
            MindMapLayout::LeftToRight => MindMapLayout::Radial,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MindMapLayout::Radial => "Radial",
            MindMapLayout::LeftToRight => "Tree",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphLayoutMode {
    ForceDirected,
    RadialRings,
}

impl GraphLayoutMode {
    pub fn toggle(self) -> Self {
        match self {
            GraphLayoutMode::ForceDirected => GraphLayoutMode::RadialRings,
            GraphLayoutMode::RadialRings => GraphLayoutMode::ForceDirected,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GraphLayoutMode::ForceDirected => "Force",
            GraphLayoutMode::RadialRings => "Radial",
        }
    }
}
