use axum::{
    Router,
    body::Bytes,
    extract::State as Shared,
    http::{HeaderMap, Method, StatusCode, Uri, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use remarkable_cli::library::Library;
use remarkable_cloud::{
    Client, ClientOptions, Config, Endpoints, FileUpdate, RootState, SchemaEntry, content_hash,
    encode_cloud_manifest,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
pub const SOURCE: &str = "11111111-1111-4111-8111-111111111111";
pub const DEST: &str = "22222222-2222-4222-8222-222222222222";
pub const FOLDER: &str = "33333333-3333-4333-8333-333333333333";
pub const PDF: &[u8] = include_bytes!("../fixtures/links.pdf");
pub const RM: &[u8] = include_bytes!("../fixtures/sample.rm");
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}
pub struct State {
    pub root: RootState,
    pub blobs: HashMap<String, Vec<u8>>,
    pub requests: Vec<Request>,
    pub commit_status: u16,
    pub root_delay: Duration,
    pub reject_status: u16,
    pub corrupt_after_commit: bool,
    pub guard_change: bool,
    pub root_reads: usize,
    pub mutate_on_root_read: Option<(usize, String, Vec<FileUpdate>)>,
}
impl State {
    pub fn document(&mut self, id: &str, name: &str, parent: &str, content: Value, ink: bool) {
        let mut files=vec![FileUpdate{name:format!("{id}.metadata"),data:serde_json::to_vec(&json!({"type":"DocumentType","visibleName":name,"parent":parent,"lastModified":"1000","unknown":9007199254740993u64})).unwrap()},FileUpdate{name:format!("{id}.content"),data:serde_json::to_vec(&content).unwrap()},FileUpdate{name:format!("{id}.pdf"),data:PDF.into()},FileUpdate{name:format!("{id}.pagedata"),data:b"Blank\nBlank\n".to_vec()}];
        if ink {
            files.push(FileUpdate {
                name: format!("{id}/p0.rm"),
                data: RM.into(),
            });
        }
        self.put_item(id, files);
    }
    pub fn collection(&mut self, id: &str, name: &str, parent: &str) {
        self.put_item(
            id,
            vec![FileUpdate {
                name: format!("{id}.metadata"),
                data: serde_json::to_vec(
                    &json!({"type":"CollectionType","visibleName":name,"parent":parent}),
                )
                .unwrap(),
            }],
        );
    }
    pub fn put_item(&mut self, id: &str, files: Vec<FileUpdate>) {
        let mut entries = Vec::new();
        for file in &files {
            let hash = content_hash(&file.data);
            self.blobs.insert(hash.clone(), file.data.clone());
            entries.push(SchemaEntry::new(
                &hash,
                &file.name,
                0,
                file.data.len() as i64,
            ));
        }
        let document = encode_cloud_manifest(&entries, false).unwrap();
        self.blobs.insert(document.hash.clone(), document.data);
        let old = remarkable_cloud::parse_manifest(
            std::str::from_utf8(&self.blobs[&self.root.hash]).unwrap(),
            &self.root.hash,
        )
        .unwrap();
        let mut entries: Vec<_> = old
            .entries
            .into_iter()
            .filter(|e| e.id != "." && e.id != id)
            .collect();
        entries.push(SchemaEntry::new(
            &document.hash,
            id,
            files.len() as i64,
            document.size,
        ));
        let root = encode_cloud_manifest(&entries, true).unwrap();
        self.root.hash = root.hash.clone();
        self.blobs.insert(root.hash, root.data);
    }
    pub fn files(&self, id: &str) -> BTreeMap<String, Vec<u8>> {
        let root = remarkable_cloud::parse_manifest(
            std::str::from_utf8(&self.blobs[&self.root.hash]).unwrap(),
            &self.root.hash,
        )
        .unwrap();
        let hash = &root.find(id).unwrap().hash;
        let doc =
            remarkable_cloud::parse_manifest(std::str::from_utf8(&self.blobs[hash]).unwrap(), hash)
                .unwrap();
        doc.entries
            .into_iter()
            .map(|e| (e.id, self.blobs[&e.hash].clone()))
            .collect()
    }
    pub fn commits(&self) -> usize {
        self.requests
            .iter()
            .filter(|r| r.method == "PUT" && r.path == "/sync/v3/root")
            .count()
    }
    pub fn writes(&self) -> usize {
        self.requests.iter().filter(|r| r.method == "PUT").count()
    }
}
pub fn content(ids: &[&str]) -> Value {
    json!({"fileType":"pdf","pageCount":ids.len(),"pages":ids,"zoomMode":"bestFit","unknown":{"large":9007199254740993u64}})
}
pub struct Cloud {
    pub url: String,
    pub state: Arc<Mutex<State>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Default for Cloud {
    fn default() -> Self {
        Self::new()
    }
}
impl Cloud {
    pub fn new() -> Self {
        let empty = encode_cloud_manifest(&[], true).unwrap();
        let state = Arc::new(Mutex::new(State {
            root: RootState {
                hash: empty.hash.clone(),
                generation: 4,
                schema_version: 4,
            },
            blobs: HashMap::from([(empty.hash, empty.data)]),
            requests: vec![],
            commit_status: 200,
            root_delay: Duration::ZERO,
            reject_status: 0,
            corrupt_after_commit: false,
            guard_change: false,
            root_reads: 0,
            mutate_on_root_read: None,
        }));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let app = Router::new().fallback(answer).with_state(state.clone());
        let thread = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let server = async { axum::serve(listener, app).await.unwrap() };
                // Dropping the server closes connections clients keep alive.
                tokio::select! { _ = stopped => {}, () = server => {} }
            });
        });
        Self {
            url,
            state,
            stop: Some(stop),
            thread: Some(thread),
        }
    }
    pub fn seeded() -> Self {
        let cloud = Self::new();
        {
            let mut state = cloud.state.lock().unwrap();
            state.collection(FOLDER, "Folder", "");
            state.document(SOURCE, "Source", "", content(&["p0", "p1"]), true);
            state.document(DEST, "Destination", FOLDER, content(&["d0", "d1"]), false);
        }
        cloud
    }
    pub fn client(&self) -> Library {
        self.library(None)
    }
    pub fn library(&self, cache: Option<std::path::PathBuf>) -> Library {
        let client = Client::new(ClientOptions {
            config: Config {
                device_token: "fake-device".into(),
                user_token: "fake-user".into(),
            },
            endpoints: Endpoints {
                raw_host: self.url.clone(),
                storage_host: self.url.clone(),
                webapp_host: self.url.clone(),
            },
            auth_base_url: self.url.clone(),
            auto_renew: false,
            ..Default::default()
        })
        .unwrap();
        Library::new(client, cache)
    }
    pub fn config(&self, path: &std::path::Path) {
        Config {
            device_token: "fake-device".into(),
            user_token: "fake-user".into(),
        }
        .write_file(path)
        .unwrap();
    }
}
async fn answer(
    Shared(shared): Shared<Arc<Mutex<State>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request = Request {
        method: method.to_string(),
        path: uri.to_string(),
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect(),
        body: body.to_vec(),
    };
    let (status, body, delay) = {
        let mut state = shared.lock().unwrap();
        state.requests.push(request.clone());
        if state.reject_status != 0 {
            (state.reject_status, b"rejected".to_vec(), Duration::ZERO)
        } else if request.path == "/token/json/2/device/new" {
            (200, b"fake-device".to_vec(), Duration::ZERO)
        } else if request.path == "/token/json/2/user/new" {
            (200, b"fake-user".to_vec(), Duration::ZERO)
        } else if request.path == "/sync/v3/root" {
            if request.method == "PUT" {
                if state.commit_status == 200 {
                    let root: Value = serde_json::from_slice(&request.body).unwrap();
                    assert_eq!(root["generation"], state.root.generation);
                    state.root.hash = root["hash"].as_str().unwrap().into();
                    state.root.generation += 1;
                    if state.corrupt_after_commit {
                        let hash = state.root.hash.clone();
                        state.blobs.insert(hash, b"invalid".to_vec());
                    }
                }
                (
                    state.commit_status,
                    serde_json::to_vec(&state.root).unwrap(),
                    state.root_delay,
                )
            } else {
                state.root_reads += 1;
                if let Some((at, _, _)) = &state.mutate_on_root_read
                    && *at == state.root_reads
                    && let Some((_, id, files)) = state.mutate_on_root_read.take()
                {
                    state.put_item(&id, files);
                    state.root.generation += 1;
                }
                if state.guard_change && state.root_reads > 2 {
                    state.root.generation += 1;
                }
                (
                    200,
                    serde_json::to_vec(&state.root).unwrap(),
                    Duration::ZERO,
                )
            }
        } else if let Some(hash) = request.path.strip_prefix("/sync/v3/files/") {
            if request.method == "PUT" {
                assert!(request.headers.contains_key("rm-filename"));
                state.blobs.insert(hash.into(), request.body);
                (201, vec![], Duration::ZERO)
            } else {
                state
                    .blobs
                    .get(hash)
                    .map_or((404, b"missing".to_vec(), Duration::ZERO), |b| {
                        (200, b.clone(), Duration::ZERO)
                    })
            }
        } else {
            (404, b"unknown endpoint".to_vec(), Duration::ZERO)
        }
    };
    tokio::time::sleep(delay).await;
    (
        StatusCode::from_u16(status).unwrap(),
        [(CONTENT_TYPE, "application/octet-stream")],
        body,
    )
        .into_response()
}
impl Drop for Cloud {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}
