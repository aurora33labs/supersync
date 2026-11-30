use anyhow::{Result, bail};
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use supersync_client::{Client, Method, TransferControl};
use supersync_core::*;

#[derive(Clone)]
struct Connector {
    client: Client,
    roots: Arc<Vec<PathBuf>>,
    state: PathBuf,
    tool_router: ToolRouter<Self>,
}
#[derive(Deserialize, JsonSchema)]
struct ProjectArgs {
    project_id: String,
    cursor: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct ItemArgs {
    item_id: String,
    version: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct PublishArgs {
    project_id: String,
    path: String,
    title: String,
    #[schemars(description = "Stable key to retry the same publication without duplicating it")]
    idempotency_key: String,
}
#[derive(Deserialize, JsonSchema)]
struct NoteArgs {
    project_id: String,
    title: String,
    body: String,
    idempotency_key: String,
}
#[derive(Deserialize, JsonSchema)]
struct UpdateArgs {
    item_id: String,
    base_version: i64,
    title: String,
    body: String,
}
#[derive(Deserialize, JsonSchema)]
struct DownloadArgs {
    item_id: String,
    version: i64,
    file_id: String,
    output: String,
}
fn result<T: serde::Serialize>(value: Result<T>) -> std::result::Result<CallToolResult, ErrorData> {
    value
        .and_then(|v| Ok(serde_json::to_string(&v)?))
        .map(|text| CallToolResult::success(vec![ContentBlock::text(text)]))
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))
}
impl Connector {
    async fn allowed(&self, path: &Path, output: bool) -> Result<PathBuf> {
        let canonical = if output {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let parent = tokio::fs::canonicalize(parent).await?;
            parent.join(
                path.file_name()
                    .ok_or_else(|| anyhow::anyhow!("Invalid destination"))?,
            )
        } else {
            tokio::fs::canonicalize(path).await?
        };
        if !self.roots.iter().any(|root| canonical.starts_with(root)) {
            bail!("The path is outside the connector's allowed directories");
        }
        if output && tokio::fs::try_exists(&canonical).await? {
            bail!("The destination already exists");
        }
        Ok(canonical)
    }
}
#[tool_router]
impl Connector {
    fn new(client: Client, roots: Vec<PathBuf>, state: PathBuf) -> Self {
        Self {
            client,
            roots: Arc::new(roots),
            state,
            tool_router: Self::tool_router(),
        }
    }
    #[tool(description = "Lists the projects the token can access")]
    async fn list_projects(&self) -> std::result::Result<CallToolResult, ErrorData> {
        result(self.client.projects().await)
    }
    #[tool(
        description = "Lists the catalog without downloading files; returns a cursor for the next page"
    )]
    async fn list_items(
        &self,
        Parameters(p): Parameters<ProjectArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(self.client.items(&p.project_id, p.cursor).await)
    }
    #[tool(description = "Reads a note or revision; does not download attachments")]
    async fn read_item(
        &self,
        Parameters(p): Parameters<ItemArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(self.client.revision(&p.item_id, p.version).await)
    }
    #[tool(description = "Version history of an item")]
    async fn list_versions(
        &self,
        Parameters(p): Parameters<ItemArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(
            self.client
                .call::<serde_json::Value>(
                    Method::GET,
                    &format!("/items/{}/revisions", p.item_id),
                    None,
                )
                .await,
        )
    }
    #[tool(
        description = "Publishes a local file from an allowed directory. Reuse the same key for retries"
    )]
    async fn publish_file(
        &self,
        Parameters(p): Parameters<PublishArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(
            async {
                let path = self.allowed(Path::new(&p.path), false).await?;
                let checkpoint = self.state.join(format!(
                    "{}.upload",
                    supersync_client_hash(&p.idempotency_key)
                ));
                let upload = self
                    .client
                    .upload(
                        &p.project_id,
                        &path,
                        &checkpoint,
                        &TransferControl::default(),
                    )
                    .await?;
                let input = Publication {
                    kind: "artifact".into(),
                    title: p.title,
                    body: String::new(),
                    tags: vec![],
                    upload_ids: vec![upload],
                    base_version: None,
                    origin: Some("MCP".into()),
                };
                self.client
                    .publish(&p.project_id, &input, &p.idempotency_key)
                    .await
            }
            .await,
        )
    }
    #[tool(description = "Creates a versioned note in a project")]
    async fn create_note(
        &self,
        Parameters(p): Parameters<NoteArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(
            self.client
                .publish(
                    &p.project_id,
                    &Publication {
                        kind: "note".into(),
                        title: p.title,
                        body: p.body,
                        tags: vec![],
                        upload_ids: vec![],
                        base_version: None,
                        origin: Some("MCP".into()),
                    },
                    &p.idempotency_key,
                )
                .await,
        )
    }
    #[tool(
        description = "Updates a note with conflict detection; never overwrites a newer version"
    )]
    async fn update_note(
        &self,
        Parameters(p): Parameters<UpdateArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(
            async {
                let old = self
                    .client
                    .revision(&p.item_id, Some(p.base_version))
                    .await?;
                if !old.attachments.is_empty() {
                    bail!("The note has attachments; edit it in the web app to keep them");
                }
                self.client
                    .revise(
                        &p.item_id,
                        &Publication {
                            kind: "note".into(),
                            title: p.title,
                            body: p.body,
                            tags: old.tags,
                            upload_ids: vec![],
                            base_version: Some(p.base_version),
                            origin: Some("MCP".into()),
                        },
                    )
                    .await
            }
            .await,
        )
    }
    #[tool(
        description = "Downloads an explicitly requested attachment into an allowed directory and verifies its integrity"
    )]
    async fn download_file(
        &self,
        Parameters(p): Parameters<DownloadArgs>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        result(
            async {
                let out = self.allowed(Path::new(&p.output), true).await?;
                let revision = self.client.revision(&p.item_id, Some(p.version)).await?;
                let file = revision
                    .attachments
                    .iter()
                    .find(|f| f.id == p.file_id)
                    .ok_or_else(|| anyhow::anyhow!("Attachment not found"))?;
                self.client
                    .download(
                        &p.item_id,
                        p.version,
                        file,
                        &out,
                        &TransferControl::default(),
                    )
                    .await?;
                Ok(serde_json::json!({"downloaded":out,"sha256":file.sha256}))
            }
            .await,
        )
    }
}
// Stable, path-safe state filename; publication idempotency itself is enforced by the API.
fn supersync_client_hash(value: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Connector {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("supersync", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Publish and browse files and notes in SuperSync. Use list_projects to get the project_id. \
                 Only paths inside the configured roots can be published or downloaded.",
            )
    }
}
pub async fn serve(client: Client, roots: Vec<PathBuf>, state: PathBuf) -> Result<()> {
    let mut allowed = Vec::new();
    for root in roots {
        allowed.push(tokio::fs::canonicalize(root).await?);
    }
    let service = Connector::new(client, allowed, state)
        .serve(rmcp::transport::stdio())
        .await?;
    service.waiting().await?;
    Ok(())
}
