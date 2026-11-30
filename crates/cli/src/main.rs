mod mcp;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use supersync_client::{Client, Method, TransferControl};
use supersync_core::*;

#[derive(Parser)]
#[command(
    name = "supersync",
    about = "Publish to and browse your SuperSync shared space",
    after_help = "Examples:
  supersync projects list --json                      # project ids
  supersync list --project PROJECT_ID --json          # catalog
  supersync put report.pdf --project PROJECT_ID --title 'Report'
  supersync note create --project PROJECT_ID --title 'Notes' --file notes.md
  supersync history ITEM_ID
  supersync get ITEM_ID --output copy.pdf

Set SUPERSYNC_SERVER and SUPERSYNC_TOKEN (create the token in the web app: Settings → AI agents),
or save them once with `supersync login USER --save` or `supersync save-token`.
For Claude Code or Codex the remote MCP is easier: the same screen shows a ready
`claude mcp add …` command. Exit codes: 1 failure, 3 authentication or permission,
4 version conflict."
)]
struct Args {
    /// Server URL; by default the single saved one, else http://127.0.0.1:8787.
    #[arg(long, env = "SUPERSYNC_SERVER")]
    server: Option<String>,
    #[arg(long, env = "SUPERSYNC_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// JSON output for scripts and agents
    #[arg(long, global = true)]
    json: bool,
    #[arg(
        long,
        env = "SUPERSYNC_STATE_DIR",
        default_value = ".supersync-transfers"
    )]
    state_dir: PathBuf,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Sign in and print a session token (asks for the password)
    Login {
        username: String,
        /// Keep the token in this computer's SuperSync settings instead of printing it.
        #[arg(long)]
        save: bool,
    },
    /// Save a token created in the web app for this server (asks for it, hidden)
    SaveToken,
    /// List or create projects
    Projects {
        #[command(subcommand)]
        command: Projects,
    },
    /// Publish a local file (resumable upload, idempotent with --key)
    Put {
        file: PathBuf,
        #[arg(long)]
        project: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        key: Option<String>,
    },
    /// Create or update text or Markdown notes
    Note {
        #[command(subcommand)]
        command: Notes,
    },
    /// List a project's catalog without downloading files
    List {
        #[arg(long)]
        project: String,
        #[arg(long)]
        cursor: Option<i64>,
    },
    /// Version history of a publication
    History { id: String },
    /// Download the file of a single-attachment publication and verify its hash
    Get {
        id: String,
        #[arg(long)]
        version: Option<i64>,
        #[arg(long)]
        output: PathBuf,
    },
    /// Pending uploads: list and resume
    Transfers {
        #[command(subcommand)]
        command: Transfers,
    },
    /// Local stdio MCP server (offline alternative to the remote /mcp)
    Mcp {
        #[command(subcommand)]
        command: Mcp,
    },
}
#[derive(Subcommand)]
enum Projects {
    List,
    Create {
        name: String,
        /// Workflow template: `basic` (draft, review, approved, final) or `social`.
        #[arg(long, default_value = "basic")]
        workflow: String,
        /// Language of the status names (`es`, `en`); the server's default otherwise.
        #[arg(long)]
        locale: Option<String>,
    },
}
#[derive(Subcommand)]
enum Notes {
    Create {
        #[arg(long)]
        project: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        key: Option<String>,
    },
    Update {
        id: String,
        #[arg(long)]
        base_version: i64,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        title: Option<String>,
    },
}
#[derive(Subcommand)]
enum Transfers {
    List,
    Resume { id: String },
}
#[derive(Subcommand)]
enum Mcp {
    Serve {
        #[arg(long = "root")]
        roots: Vec<PathBuf>,
    },
}
#[derive(serde::Serialize, serde::Deserialize)]
struct PendingPublication {
    project: String,
    file: PathBuf,
    title: String,
    key: String,
    upload_id: Option<String>,
}
fn print<T: serde::Serialize>(value: &T, json: bool) -> Result<()> {
    println!(
        "{}",
        if json {
            serde_json::to_string(value)?
        } else {
            serde_json::to_string_pretty(value)?
        }
    );
    Ok(())
}
#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("{e:#}");
        let code = e
            .downcast_ref::<supersync_client::RemoteError>()
            .map(|e| match e.status {
                401 | 403 => 3,
                409 => 4,
                _ => 1,
            })
            .unwrap_or(1);
        std::process::exit(code);
    }
}
/// This computer's saved tokens, one per server (`login --save`, `save-token`).
fn credentials_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("supersync").join("credentials.json"))
}
fn saved_tokens() -> std::collections::HashMap<String, String> {
    credentials_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn saved_token(server: &str) -> Option<String> {
    saved_tokens().get(server.trim_end_matches('/')).cloned()
}
fn save_token(server: &str, token: &str) -> Result<PathBuf> {
    let path = credentials_path().context("Could not find this computer's settings folder")?;
    let mut all: std::collections::HashMap<String, String> = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    all.insert(server.trim_end_matches('/').to_string(), token.to_string());
    std::fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(&all)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&temp, &path)?;
    Ok(path)
}

async fn run() -> Result<()> {
    let args = Args::parse();
    let server = args
        .server
        .clone()
        // With a single saved server, that one.
        .or_else(|| {
            let saved = saved_tokens();
            (saved.len() == 1).then(|| saved.into_keys().next().unwrap())
        })
        .unwrap_or_else(|| "http://127.0.0.1:8787".into());
    let token = args
        .token
        .clone()
        .or_else(|| saved_token(&server))
        .unwrap_or_default();
    let client = Client::new(&server, token)?;
    match args.command {
        Command::SaveToken => {
            let token = rpassword::prompt_password(format!("Token for {server}: "))?;
            let token = token.trim();
            if token.is_empty() {
                anyhow::bail!("No token given");
            }
            let probe = Client::new(&server, token)?;
            probe
                .projects()
                .await
                .context("The server didn't accept this token")?;
            let path = save_token(&server, token)?;
            eprintln!("Saved in {}.", path.display());
        }
        Command::Login { username, save } => {
            let password = rpassword::prompt_password("Password: ")?;
            let session = match client.login_step(username, password).await? {
                supersync_client::LoginStep::Session(session) => session,
                supersync_client::LoginStep::Code(challenge) => {
                    let code = rpassword::prompt_password("Two-step code (or a recovery code): ")?;
                    client
                        .login_code(challenge, code.trim().to_string())
                        .await?
                }
            };
            if save {
                let path = save_token(&server, &session.token)?;
                eprintln!(
                    "Signed in as {}; token saved in {}.",
                    session.username,
                    path.display()
                );
            } else {
                print(&session, args.json)?;
                eprintln!(
                    "The session token is shown once. Put it in SUPERSYNC_TOKEN, or sign in with --save; for agents create a restricted token in the web app."
                );
            }
        }
        Command::Projects { command } => match command {
            Projects::List => print(&client.projects().await?, args.json)?,
            Projects::Create {
                name,
                workflow,
                locale,
            } => {
                let p: Project = client
                    .call(
                        Method::POST,
                        "/projects",
                        Some(&serde_json::json!({"name":name,"workflow":{"template":workflow,"locale":locale}})),
                    )
                    .await?;
                print(&p, args.json)?;
            }
        },
        Command::List { project, cursor } => {
            print(&client.items(&project, cursor).await?, args.json)?
        }
        Command::History { id } => {
            let value: serde_json::Value = client
                .call(Method::GET, &format!("/items/{id}/revisions"), None)
                .await?;
            print(&value, args.json)?;
        }
        Command::Put {
            file,
            project,
            title,
            key,
        } => {
            let file = tokio::fs::canonicalize(file).await?;
            let title = title.unwrap_or(
                file.file_name()
                    .context("Invalid file name")?
                    .to_string_lossy()
                    .into_owned(),
            );
            let id = uuid::Uuid::new_v4().to_string();
            let pending = PendingPublication {
                project,
                file,
                title,
                key: key.unwrap_or(id.clone()),
                upload_id: None,
            };
            let path = args.state_dir.join(format!("{id}.json"));
            supersync_client::write_json(&path, &pending).await?;
            let result = send_pending(&client, &path).await?;
            print(&result, args.json)?;
        }
        Command::Note { command } => match command {
            Notes::Create {
                project,
                title,
                file,
                key,
            } => {
                let input = Publication {
                    kind: "note".into(),
                    title,
                    body: tokio::fs::read_to_string(file).await?,
                    tags: vec![],
                    upload_ids: vec![],
                    base_version: None,
                    origin: Some("CLI".into()),
                };
                let key = key.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                print(&client.publish(&project, &input, &key).await?, args.json)?;
            }
            Notes::Update {
                id,
                base_version,
                file,
                title,
            } => {
                let old = client.revision(&id, Some(base_version)).await?;
                if !old.attachments.is_empty() {
                    anyhow::bail!("This note has attachments; edit it in the web app to keep them");
                }
                let input = Publication {
                    kind: "note".into(),
                    title: title.unwrap_or(old.title),
                    body: tokio::fs::read_to_string(file).await?,
                    tags: old.tags,
                    upload_ids: vec![],
                    base_version: Some(base_version),
                    origin: Some("CLI".into()),
                };
                print(&client.revise(&id, &input).await?, args.json)?;
            }
        },
        Command::Get {
            id,
            version,
            output,
        } => {
            let revision = client.revision(&id, version).await?;
            if revision.attachments.len() != 1 {
                anyhow::bail!(
                    "The item must have exactly one file; use the web app to pick an attachment"
                );
            }
            client
                .download(
                    &id,
                    revision.version,
                    &revision.attachments[0],
                    &output,
                    &TransferControl::default(),
                )
                .await?;
            print(&serde_json::json!({"downloaded":output}), args.json)?;
        }
        Command::Transfers { command } => match command {
            Transfers::List => {
                let mut jobs = Vec::new();
                if let Ok(mut dir) = tokio::fs::read_dir(&args.state_dir).await {
                    while let Some(entry) = dir.next_entry().await? {
                        if entry.path().extension().is_some_and(|x| x == "json")
                            && let Ok(p) = serde_json::from_slice::<PendingPublication>(
                                &tokio::fs::read(entry.path()).await?,
                            )
                        {
                            jobs.push(serde_json::json!({"id":entry.path().file_stem().unwrap().to_string_lossy(),"project":p.project,"file":p.file,"title":p.title}));
                        }
                    }
                }
                print(&jobs, args.json)?;
            }
            Transfers::Resume { id } => {
                if id.contains(['/', '\\']) || uuid::Uuid::parse_str(&id).is_err() {
                    anyhow::bail!("Invalid transfer id");
                }
                print(
                    &send_pending(&client, &args.state_dir.join(format!("{id}.json"))).await?,
                    args.json,
                )?;
            }
        },
        Command::Mcp {
            command: Mcp::Serve { roots },
        } => {
            let roots = if roots.is_empty() {
                vec![std::env::current_dir()?]
            } else {
                roots
            };
            mcp::serve(client, roots, args.state_dir).await?;
        }
    }
    Ok(())
}
async fn send_pending(client: &Client, path: &std::path::Path) -> Result<Published> {
    let mut pending: PendingPublication = serde_json::from_slice(&tokio::fs::read(path).await?)?;
    let checkpoint = path.with_extension("upload");
    if pending.upload_id.is_none() {
        pending.upload_id = Some(
            client
                .upload(
                    &pending.project,
                    &pending.file,
                    &checkpoint,
                    &TransferControl::default(),
                )
                .await?,
        );
        supersync_client::write_json(path, &pending).await?;
    }
    let input = Publication {
        kind: "file".into(),
        title: pending.title,
        body: String::new(),
        tags: vec![],
        upload_ids: vec![pending.upload_id.unwrap()],
        base_version: None,
        origin: Some("CLI".into()),
    };
    let result = client
        .publish(&pending.project, &input, &pending.key)
        .await?;
    tokio::fs::remove_file(path).await?;
    let _ = tokio::fs::remove_file(checkpoint).await;
    Ok(result)
}
