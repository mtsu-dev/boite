//! What a flow is made of.

/// Where a flow goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Along {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

impl Along {
    pub fn of(name: &str) -> Option<Self> {
        Some(match name {
            "TB" | "TD" | "v" => Self::Down,
            "BT" | "^" => Self::Up,
            "LR" | ">" => Self::Right,
            "RL" | "<" => Self::Left,
            _ => return None,
        })
    }

    pub const fn is_beside(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    pub const fn upright(self) -> Self {
        match self {
            Self::Right => Self::Down,
            Self::Left => Self::Up,
            along => along,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Box,
    Round,
    Stadium,
    /// With a second line at its sides.
    Routine,
    Drum,
    Circle,
    Ring,
    Flag,
    Diamond,
    Hexagon,
    /// Its sides lean right, or left.
    Lean(bool),
    /// Narrower at the top, or at the bottom.
    Trapeze(bool),
    /// Only its words.
    Bare,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub form: Form,
    pub label: String,
    /// The group it is in.
    pub group: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Head {
    #[default]
    None,
    Arrow,
    Circle,
    Cross,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    #[default]
    Line,
    Thick,
    Dotted,
    /// Only holds two apart.
    Hidden,
}

/// One end of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Node(usize),
    Group(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: End,
    pub to: End,
    pub label: String,
    pub ink: Ink,
    pub heads: (Head, Head),
    /// How many ranks it goes down, at least.
    pub length: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub label: String,
    pub group: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub along: Along,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}
