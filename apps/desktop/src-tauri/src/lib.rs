use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};
use supersync_client::{Client, Method, TransferControl};
use supersync_core::*;
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{Mutex, Semaphore};

#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    server: String,
    user_id: String,
    username: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct PreparedFile {
    id: String,
    name: String,
    path: PathBuf,
    size: u64,
}
#[derive(Clone, Serialize, Deserialize)]
struct Draft {
    id: String,
    project_id: String,
    kind: String,
    title: String,
    body: String,
    tags: Vec<String>,
    files: Vec<PreparedFile>,
    item_id: Option<String>,
    base_version: Option<i64>,
    #[serde(default)]
    keep_upload_ids: Vec<String>,
    #[serde(default)]
    uploaded: HashMap<String, String>,
    #[serde(default = "paused")]
    status: String,
    #[serde(default)]
    error: Option<String>,
}
fn paused() -> String {
    "paused".into()
}
#[derive(Clone, Serialize, Deserialize)]
struct DownloadJob {
    id: String,
    item_id: String,
    version: i64,
    file: Attachment,
    output: PathBuf,
    status: String,
    error: Option<String>,
}
struct Desktop {
    root: PathBuf,
    profile: Mutex<Option<Profile>>,
    client: Mutex<Option<Client>>,
    cache: Mutex<HashMap<String, serde_json::Value>>,
    controls: Mutex<HashMap<String, TransferControl>>,
    draft_lock: Mutex<()>,
    identity_lock: Mutex<()>,
    allowed: std::sync::Mutex<HashSet<PathBuf>>,
    slots: Arc<Semaphore>,
}
fn alias(p: &Profile) -> String {
    hex::encode(Sha256::digest(
        format!("{}:{}", p.server, p.user_id).as_bytes(),
    ))
}
fn credential(p: &Profile) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new("app.supersync.desktop", &alias(p))?)
}
fn folder(d: &Desktop, p: &Profile) -> PathBuf {
    d.root.join(alias(p))
}
async fn current(d: &Desktop) -> Result<(Profile, PathBuf)> {
    let p = d.profile.lock().await.clone().context("Inicia sesión")?;
    let dir = folder(d, &p);
    Ok((p, dir))
}
async fn client(d: &Desktop) -> Result<Client> {
    d.client
        .lock()
        .await
        .clone()
        .context("Necesitas una sesión válida para publicar o transferir")
}
fn error(e: anyhow::Error) -> String {
    e.to_string()
}
async fn records<T: serde::de::DeserializeOwned>(dir: &Path) -> Result<Vec<T>> {
    let mut values = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Some(entry) = entries.next_entry().await? {
            if entry.path().extension().is_some_and(|e| e == "json") {
                if let Ok(v) = serde_json::from_slice(&tokio::fs::read(entry.path()).await?) {
                    values.push(v);
                }
            }
        }
    }
    Ok(values)
}
fn valid_id(value: &str) -> Result<()> {
    uuid::Uuid::parse_str(value)?;
    Ok(())
}

#[tauri::command]
async fn boot(d: tauri::State<'_, Desktop>) -> std::result::Result<serde_json::Value, String> {
    async{
 let _identity_guard=d.identity_lock.lock().await;
  let p=d.profile.lock().await.clone();let mut drafts=Vec::<Draft>::new();let mut downloads=Vec::<DownloadJob>::new();
  if let Some(p)=&p{let dir=folder(&d,p);drafts=records(&dir.join("drafts")).await?;downloads=records(&dir.join("downloads")).await?;
   let controls = d.controls.lock().await;
   for draft in &mut drafts{if draft.status=="running" && !controls.contains_key(&draft.id){draft.status="paused".into();}}
   for job in &mut downloads{if job.status=="running" && !controls.contains_key(&job.id){job.status="paused".into();}}
  }
  Ok(serde_json::json!({"profile":p,"cache":d.cache.lock().await.clone(),"drafts":drafts,"downloads":downloads,"authenticated":d.client.lock().await.is_some()}))
 }.await.map_err(error)
}
#[tauri::command]
async fn login(
    d: tauri::State<'_, Desktop>,
    server: String,
    username: String,
    password: String,
) -> std::result::Result<serde_json::Value, String> {
    async {
        let c = Client::new(&server, "")?;
        let session = c.login(username, password).await?;
        activate(&d, server, session).await
    }
    .await
    .map_err(error)
}
async fn activate(d: &Desktop, server: String, session: Session) -> Result<serde_json::Value> {
    let _draft_guard = d.draft_lock.lock().await;
    let _identity_guard = d.identity_lock.lock().await;
    if !d.controls.lock().await.is_empty() {
        bail!("Pausa las transferencias antes de cambiar o reconectar la sesión");
    }
    let p = Profile {
        server: server.trim_end_matches('/').into(),
        user_id: session.user_id,
        username: session.username,
    };
    let remembered = credential(&p)
        .and_then(|entry| entry.set_password(&session.token).map_err(Into::into))
        .is_ok();
    let c = Client::new(&p.server, session.token)?;
    let dir = folder(d, &p);
    tokio::fs::create_dir_all(&dir).await?;
    let cache = tokio::fs::read(dir.join("cache.json"))
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    *d.profile.lock().await = Some(p.clone());
    *d.client.lock().await = Some(c);
    *d.cache.lock().await = cache;
    supersync_client::write_json(&d.root.join("active.json"), &p).await?;
    Ok(serde_json::json!({"profile":p,"remembered":remembered}))
}
#[tauri::command]
async fn accept_invite(
    d: tauri::State<'_, Desktop>,
    server: String,
    invite: String,
    username: String,
    password: String,
    display_name: String,
) -> std::result::Result<serde_json::Value, String> {
    async{let c=Client::new(&server,"")?;let session:Session=c.call(Method::POST,"/auth/accept",Some(&serde_json::json!({"invite":invite,"username":username,"password":password,"display_name":display_name}))).await?;activate(&d,server,session).await}.await.map_err(error)
}
#[tauri::command]
async fn logout(d: tauri::State<'_, Desktop>) -> std::result::Result<(), String> {
    async {
        let _identity_guard = d.identity_lock.lock().await;
        if !d.controls.lock().await.is_empty() {
            bail!("Pausa las transferencias antes de cerrar sesión");
        }
        if let Ok(c) = client(&d).await {
            let _ = c.empty(Method::POST, "/auth/logout", None).await;
        }
        if let Some(p) = d.profile.lock().await.take() {
            if let Ok(entry) = credential(&p) {
                let _ = entry.delete_credential();
            }
        }
        *d.client.lock().await = None;
        d.cache.lock().await.clear();
        let _ = tokio::fs::remove_file(d.root.join("active.json")).await;
        Ok(())
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn api(
    d: tauri::State<'_, Desktop>,
    method: String,
    path: String,
    body: Option<serde_json::Value>,
) -> std::result::Result<serde_json::Value, String> {
    async {
        if !path.starts_with('/') || path.contains("..") || path.len() > 4096 {
            bail!("Ruta inválida");
        }
        let method = Method::from_bytes(method.as_bytes())?;
        let (profile, dir, credentials) = {
            let _identity_guard = d.identity_lock.lock().await;
            let (profile, dir) = current(&d).await?;
            (profile, dir, client(&d).await)
        };
        let fetched = match credentials {
            Ok(c) => {
                if matches!(method, Method::DELETE)
                    || path.ends_with("/untrash")
                    || path.ends_with("/purge")
                    || path == "/auth/reset"
                    || path.contains("/members")
                {
                    if method == Method::GET {
                        c.call::<serde_json::Value>(method.clone(), &path, body.as_ref())
                            .await
                    } else {
                        c.empty(method.clone(), &path, body.as_ref())
                            .await
                            .map(|_| serde_json::Value::Null)
                    }
                } else {
                    c.call::<serde_json::Value>(method.clone(), &path, body.as_ref())
                        .await
                }
            }
            Err(e) => Err(e),
        };
        let _identity_guard = d.identity_lock.lock().await;
        if d.profile.lock().await.as_ref().map(alias) != Some(alias(&profile)) {
            bail!("La sesión cambió; actualiza el catálogo");
        }
        match fetched {
            Ok(value) => {
                if method == Method::GET {
                    let mut cache = d.cache.lock().await;
                    cache.insert(path.clone(), value.clone());
                    supersync_client::write_json(&dir.join("cache.json"), &*cache).await?;
                }
                Ok(serde_json::json!({"data":value,"cached":false}))
            }
            Err(e) => {
                if e.downcast_ref::<supersync_client::RemoteError>()
                    .is_some_and(|e| e.status == 401)
                {
                    *d.client.lock().await = None;
                }
                let offline = e.downcast_ref::<supersync_client::RemoteError>().is_none();
                if method == Method::GET && offline {
                    if let Some(value) = d.cache.lock().await.get(&path).cloned() {
                        return Ok(serde_json::json!({"data":value,"cached":true}));
                    }
                }
                Err(e)
            }
        }
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn save_draft(
    d: tauri::State<'_, Desktop>,
    mut draft: Draft,
) -> std::result::Result<(), String> {
    async {
        let _draft_guard = d.draft_lock.lock().await;
        valid_id(&draft.id)?;
        let (_, dir) = current(&d).await?;
        if d.controls.lock().await.contains_key(&draft.id) {
            bail!("Pausa la publicación antes de editarla");
        }
        if draft.body.len() > 2 * 1024 * 1024 || draft.title.len() > 200 {
            bail!("El borrador es demasiado grande");
        }
        let path = dir.join("drafts").join(format!("{}.json", draft.id));
        if let Ok(bytes) = tokio::fs::read(&path).await {
            let old: Draft = serde_json::from_slice(&bytes)?;
            if old.status == "done" {
                bail!("La publicación ya terminó; crea otra revisión");
            }
            draft.uploaded = old.uploaded;
        }
        for f in &draft.files {
            let real = tokio::fs::canonicalize(&f.path).await?;
            if !real.starts_with(dir.join("files")) {
                bail!("Adjunto fuera del área de borradores");
            }
        }
        draft.status = "paused".into();
        draft.error = None;
        supersync_client::write_json(&path, &draft).await?;
        Ok(())
    }
    .await
    .map_err(error)
}
async fn stash(d: &Desktop, paths: Vec<PathBuf>) -> Result<Vec<PreparedFile>> {
    let (_, dir) = current(d).await?;
    let mut result = Vec::new();
    for path in paths {
        let source = tokio::fs::canonicalize(path).await?;
        if !d.allowed.lock().unwrap().remove(&source) {
            bail!("Selecciona o arrastra el archivo antes de prepararlo");
        }
        let meta = tokio::fs::metadata(&source).await?;
        if !meta.is_file() || meta.len() > DEFAULT_MAX_FILE_SIZE {
            bail!("Archivo inválido o mayor de 1 GiB");
        }
        let id = uuid::Uuid::new_v4().to_string();
        let name = source
            .file_name()
            .context("Nombre inválido")?
            .to_string_lossy()
            .into_owned();
        let target = dir.join("files").join(&id).join(&name);
        tokio::fs::create_dir_all(target.parent().unwrap()).await?;
        tokio::fs::copy(source, &target).await?;
        result.push(PreparedFile {
            id,
            name,
            path: target,
            size: meta.len(),
        });
    }
    Ok(result)
}
#[tauri::command]
async fn choose_files(
    app: tauri::AppHandle,
    d: tauri::State<'_, Desktop>,
) -> std::result::Result<Vec<PreparedFile>, String> {
    async {
        let files =
            tokio::task::spawn_blocking(move || app.dialog().file().blocking_pick_files()).await?;
        let paths = files
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.into_path())
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for p in &paths {
            let canonical = tokio::fs::canonicalize(p).await?;
            d.allowed.lock().unwrap().insert(canonical);
        }
        stash(&d, paths).await
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn stash_drop(
    d: tauri::State<'_, Desktop>,
    paths: Vec<PathBuf>,
) -> std::result::Result<Vec<PreparedFile>, String> {
    stash(&d, paths).await.map_err(error)
}
#[tauri::command]
async fn stash_paste(
    d: tauri::State<'_, Desktop>,
    name: String,
    bytes: Vec<u8>,
) -> std::result::Result<PreparedFile, String> {
    async {
        if bytes.len() > 16 * 1024 * 1024
            || name.contains(['/', '\\', '\0'])
            || name.len() > 255
            || name.trim().is_empty()
        {
            bail!("Pegado demasiado grande o nombre inválido");
        }
        let (_, dir) = current(&d).await?;
        let id = uuid::Uuid::new_v4().to_string();
        let path = dir.join("files").join(&id).join(&name);
        tokio::fs::create_dir_all(path.parent().unwrap()).await?;
        tokio::fs::write(&path, &bytes).await?;
        Ok(PreparedFile {
            id,
            name,
            path,
            size: bytes.len() as u64,
        })
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn delete_draft(d: tauri::State<'_, Desktop>, id: String) -> std::result::Result<(), String> {
    async {
        let _draft_guard = d.draft_lock.lock().await;
        valid_id(&id)?;
        if d.controls.lock().await.contains_key(&id) {
            bail!("Pausa la transferencia primero");
        }
        let (_, dir) = current(&d).await?;
        let path = dir.join("drafts").join(format!("{id}.json"));
        let draft: Draft = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
        let others = records::<Draft>(&dir.join("drafts")).await?;
        for f in draft.files {
            let file_dir = dir.join("files").join(&f.id);
            if uuid::Uuid::parse_str(&f.id).is_ok()
                && !others
                    .iter()
                    .any(|other| other.id != id && other.files.iter().any(|file| file.id == f.id))
            {
                let _ = tokio::fs::remove_dir_all(file_dir).await;
            }
        }
        tokio::fs::remove_file(path).await?;
        Ok(())
    }
    .await
    .map_err(error)
}
fn progress(app: tauri::AppHandle, id: String) -> TransferControl {
    TransferControl {
        paused: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        progress: Some(Arc::new(move |offset, total| {
            let _ = app.emit(
                "transfer-progress",
                serde_json::json!({"id":id,"offset":offset,"total":total}),
            );
        })),
    }
}
#[tauri::command]
async fn publish_draft(
    app: tauri::AppHandle,
    d: tauri::State<'_, Desktop>,
    id: String,
) -> std::result::Result<(), String> {
    async {
        let _draft_guard = d.draft_lock.lock().await;
        valid_id(&id)?;
        let c = client(&d).await?;
        let (_, dir) = current(&d).await?;
        let path = dir.join("drafts").join(format!("{id}.json"));
        let mut draft: Draft = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
        if draft.status == "done" {
            bail!("La publicación ya terminó");
        }
        let control = progress(app.clone(), id.clone());
        {
            let mut controls = d.controls.lock().await;
            if controls.contains_key(&id) {
                bail!("Transferencia ya activa");
            }
            controls.insert(id.clone(), control.clone());
        }
        draft.status = "running".into();
        if let Err(e) = supersync_client::write_json(&path, &draft).await {
            d.controls.lock().await.remove(&id);
            return Err(e);
        }
        let slots = d.slots.clone();
        tokio::spawn(async move {
            let result: Result<Published> = async {
                let _permit = slots.acquire_owned().await?;
                control.check()?;
                for file in draft.files.clone() {
                    if !draft.uploaded.contains_key(&file.id) {
                        let up = c
                            .upload(
                                &draft.project_id,
                                &file.path,
                                &dir.join("checkpoints").join(&file.id),
                                &control,
                            )
                            .await?;
                        draft.uploaded.insert(file.id, up);
                        supersync_client::write_json(&path, &draft).await?;
                    }
                }
                let mut uploads = draft.keep_upload_ids.clone();
                uploads.extend(
                    draft
                        .files
                        .iter()
                        .filter_map(|f| draft.uploaded.get(&f.id).cloned()),
                );
                let input = Publication {
                    kind: draft.kind.clone(),
                    title: draft.title.clone(),
                    body: draft.body.clone(),
                    tags: draft.tags.clone(),
                    upload_ids: uploads,
                    base_version: draft.base_version,
                    origin: Some("Tauri".into()),
                };
                control.check()?;
                if let Some(item) = &draft.item_id {
                    c.revise(item, &input).await
                } else {
                    c.publish(&draft.project_id, &input, &draft.id).await
                }
            }
            .await;
            match result {
                Ok(p) => {
                    draft.status = "done".into();
                    draft.error = None;
                    let _ = app.emit(
                        "published",
                        serde_json::json!({"publication": p, "draft_id": id}),
                    );
                }
                Err(e) => {
                    draft.status = "paused".into();
                    draft.error = Some(e.to_string());
                }
            }
            let _ = supersync_client::write_json(&path, &draft).await;
            let state = app.state::<Desktop>();
            state.controls.lock().await.remove(&id);
            let _ = app.emit("queue-changed", ());
        });
        Ok(())
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn pause_transfer(
    d: tauri::State<'_, Desktop>,
    id: String,
) -> std::result::Result<(), String> {
    if let Some(c) = d.controls.lock().await.get(&id) {
        c.paused.store(true, Ordering::Relaxed);
    }
    Ok(())
}
#[tauri::command]
async fn start_download(
    app: tauri::AppHandle,
    d: tauri::State<'_, Desktop>,
    item_id: String,
    version: i64,
    file_id: String,
) -> std::result::Result<Option<String>, String> {
    async {
        let c = client(&d).await?;
        let revision = c.revision(&item_id, Some(version)).await?;
        let file = revision
            .attachments
            .into_iter()
            .find(|f| f.id == file_id)
            .context("Adjunto no encontrado")?;
        let name = file.name.clone();
        let dialog_app = app.clone();
        let output = tokio::task::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .set_file_name(name)
                .blocking_save_file()
        })
        .await?;
        let Some(output) = output else {
            return Ok(None);
        };
        let output = output.into_path()?;
        let id = uuid::Uuid::new_v4().to_string();
        let job = DownloadJob {
            id: id.clone(),
            item_id,
            version,
            file,
            output,
            status: "paused".into(),
            error: None,
        };
        let (_, dir) = current(&d).await?;
        supersync_client::write_json(&dir.join("downloads").join(format!("{id}.json")), &job)
            .await?;
        run_download(app, &d, id.clone()).await?;
        Ok(Some(id))
    }
    .await
    .map_err(error)
}
async fn run_download(app: tauri::AppHandle, d: &Desktop, id: String) -> Result<()> {
    valid_id(&id)?;
    let c = client(d).await?;
    let (_, dir) = current(d).await?;
    let path = dir.join("downloads").join(format!("{id}.json"));
    let mut job: DownloadJob = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
    if job.status == "done" {
        bail!("La descarga ya terminó");
    }
    let control = progress(app.clone(), id.clone());
    {
        let mut controls = d.controls.lock().await;
        if controls.contains_key(&id) {
            bail!("Transferencia ya activa");
        }
        controls.insert(id.clone(), control.clone());
    }
    job.status = "running".into();
    if let Err(e) = supersync_client::write_json(&path, &job).await {
        d.controls.lock().await.remove(&id);
        return Err(e);
    }
    let slots = d.slots.clone();
    tokio::spawn(async move {
        let result: Result<()> = async {
            let _permit = slots.acquire_owned().await?;
            c.download(&job.item_id, job.version, &job.file, &job.output, &control)
                .await
        }
        .await;
        match result {
            Ok(()) => {
                job.status = "done".into();
                job.error = None;
            }
            Err(e) => {
                job.status = "paused".into();
                job.error = Some(e.to_string());
            }
        }
        let _ = supersync_client::write_json(&path, &job).await;
        app.state::<Desktop>().controls.lock().await.remove(&id);
        let _ = app.emit("queue-changed", ());
    });
    Ok(())
}
#[tauri::command]
async fn resume_download(
    app: tauri::AppHandle,
    d: tauri::State<'_, Desktop>,
    id: String,
) -> std::result::Result<(), String> {
    run_download(app, &d, id).await.map_err(error)
}
#[tauri::command]
async fn thumbnail(
    d: tauri::State<'_, Desktop>,
    item_id: String,
    version: i64,
    file_id: String,
) -> std::result::Result<Vec<u8>, String> {
    async {
        client(&d)
            .await?
            .thumbnail(&item_id, version, &file_id)
            .await
    }
    .await
    .map_err(error)
}
#[tauri::command]
async fn remove_local_download(
    d: tauri::State<'_, Desktop>,
    id: String,
    remove_file: bool,
) -> std::result::Result<(), String> {
    async {
        valid_id(&id)?;
        if d.controls.lock().await.contains_key(&id) {
            bail!("Pausa la descarga primero");
        }
        let (_, dir) = current(&d).await?;
        let path = dir.join("downloads").join(format!("{id}.json"));
        let job: DownloadJob = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
        if remove_file && job.status == "done" {
            let (_, hash) = supersync_client::file_hash(&job.output).await?;
            if hash != job.file.sha256 {
                bail!("El archivo fue modificado; no se eliminará");
            }
            tokio::fs::remove_file(&job.output).await?;
        }
        if job.status != "done" {
            let partial = supersync_client::partial_path(&job.output);
            let _ = tokio::fs::remove_file(&partial).await;
            let _ = tokio::fs::remove_file(partial.with_extension("supersync-part.json")).await;
        }
        tokio::fs::remove_file(path).await?;
        Ok(())
    }
    .await
    .map_err(error)
}
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            #[cfg(target_os = "linux")]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Err(e) = app.deep_link().register_all() {
                    eprintln!("No se pudo registrar el enlace SuperSync: {e}");
                }
            }
            let root = app.path().app_data_dir()?;
            std::fs::create_dir_all(&root)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
            }
            let profile: Option<Profile> = std::fs::read(root.join("active.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok());
            let client = profile.as_ref().and_then(|p| {
                credential(p)
                    .ok()
                    .and_then(|e| e.get_password().ok())
                    .and_then(|t| Client::new(&p.server, t).ok())
            });
            let cache = profile
                .as_ref()
                .and_then(|p| std::fs::read(root.join(alias(p)).join("cache.json")).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            app.manage(Desktop {
                root,
                profile: Mutex::new(profile),
                client: Mutex::new(client),
                cache: Mutex::new(cache),
                controls: Mutex::new(HashMap::new()),
                draft_lock: Mutex::new(()),
                identity_lock: Mutex::new(()),
                allowed: std::sync::Mutex::new(HashSet::new()),
                slots: Arc::new(Semaphore::new(2)),
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                let d = window.state::<Desktop>();
                for path in paths {
                    if let Ok(p) = std::fs::canonicalize(path) {
                        d.allowed.lock().unwrap().insert(p);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            boot,
            login,
            accept_invite,
            logout,
            api,
            save_draft,
            choose_files,
            stash_drop,
            stash_paste,
            delete_draft,
            publish_draft,
            pause_transfer,
            start_download,
            resume_download,
            thumbnail,
            remove_local_download
        ])
        .run(tauri::generate_context!())
        .expect("No se pudo iniciar SuperSync");
}
