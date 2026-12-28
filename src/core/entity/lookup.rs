use super::{IssueId, ProjectId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct ProjectMatch {
    pub id: ProjectId,
    pub name: String,
    pub url: String,
    #[serde(rename(deserialize = "archivedAt"))]
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Endpoint {
    pub id: IssueId,
    pub identifier: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Relation {
    #[serde(rename = "type")]
    pub kind: String,
    pub peer: Endpoint,
    pub incoming: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LinkKind {
    Blocks,
    BlockedBy,
    Related,
}

impl LinkKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::BlockedBy => "blocked by",
            Self::Related => "related",
        }
    }
}
