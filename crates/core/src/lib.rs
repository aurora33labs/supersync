use serde::{Deserialize, Serialize};

pub const CHUNK_SIZE: usize = 8 * 1024 * 1024;
pub const DEFAULT_MAX_FILE_SIZE: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Login {
    pub username: String,
    pub password: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user_id: String,
    pub username: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub role: String,
    pub created_at: String,
    /// Accent colour as `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// One of [`PROJECT_ICONS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Version of the cover image; 0 when there is none.
    #[serde(default)]
    pub cover: i64,
    /// Listed only because the caller is an administrator, not a member.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub admin_view: bool,
}
/// Built-in project icons. The web app draws them; keep both lists in sync.
pub const PROJECT_ICONS: &[&str] = &[
    "orbit", "wave", "prism", "blocks", "dawn", "grid", "spark", "ring", "peak", "petal", "comet",
    "knot", "drop", "arch", "dots", "leaf",
];
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub upload_id: String,
    pub name: String,
    pub size: i64,
    pub sha256: String,
    pub media_type: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemSummary {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub title: String,
    pub tags: Vec<String>,
    pub version: i64,
    pub author: String,
    pub updated_at: String,
    pub size: i64,
    pub trashed: bool,
    /// First file of the current version, for previews in catalog views.
    #[serde(default)]
    pub cover: Option<Cover>,
    #[serde(default)]
    pub files: i64,
    /// Start of the note text, for card previews.
    #[serde(default)]
    pub excerpt: String,
    /// Where it is in the project's workflow; absent when the project has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ItemStatus>,
}
/// A publication's place in its project's workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemStatus {
    pub id: String,
    pub name: String,
    pub color: String,
    /// `todo`, `active`, `done` or `closed`.
    pub category: String,
    /// When it was set, and by whom.
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cover {
    pub file_id: String,
    pub name: String,
    pub media_type: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Revision {
    pub item_id: String,
    pub project_id: String,
    pub kind: String,
    pub version: i64,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub author: String,
    pub created_at: String,
    pub attachments: Vec<Attachment>,
    pub origin: Option<String>,
    /// The item is in the trash (applies to every version).
    #[serde(default)]
    pub trashed: bool,
    /// Current workflow status (applies to every version).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ItemStatus>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Publication {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub upload_ids: Vec<String>,
    pub base_version: Option<i64>,
    pub origin: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Published {
    pub id: String,
    pub version: i64,
    pub uri: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadRequest {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub media_type: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadStatus {
    pub id: String,
    pub offset: u64,
    pub size: u64,
    pub complete: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Activity {
    pub seq: i64,
    pub project_id: String,
    pub item_id: Option<String>,
    pub action: String,
    pub author: String,
    pub created_at: String,
    /// Name of the agent token that acted for the author, if any.
    #[serde(default)]
    pub via: Option<String>,
    /// More about the change, e.g. `{"from":"New","to":"Approved"}` for `status_changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}
#[cfg(test)]
mod icon_tests {
    #[test]
    fn web_draws_every_project_icon() {
        let web = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../apps/web/src/ui/projectIcons.tsx"),
        )
        .unwrap();
        let start = web.find("const shapes").unwrap();
        let drawn: Vec<&str> = web[start..]
            .lines()
            .filter_map(|l| l.strip_prefix("  ")?.strip_suffix(": ("))
            .filter(|name| name.chars().all(|c| c.is_ascii_lowercase()))
            .collect();
        assert_eq!(drawn, super::PROJECT_ICONS);
    }
}
