use crate::{
    error::{Error, Result, ResultExt, message, read_file, settled},
    import, json,
    library::{self, Library, missing},
    output::Output,
    snapshot, validation,
};
use remarkable_cloud::{
    CreateDocumentOptions, CreateResult, FileUpdate, ItemMetadata, RootState, UpdateState,
    content_hash,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
pub const PENDING: &str = "pending-tablet-initialization";
pub const INITIALIZED: &str = "initialized";
pub const FILE_TYPE_PDF: &str = "pdf";
pub const FILE_TYPE_NOTEBOOK: &str = "notebook";
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UploadFile {
    pub name: String,
    pub sha256: String,
    pub size: i64,
}
/// Recovery evidence. It holds no credentials and survives an uncertain commit.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Evidence {
    pub version: i32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_type: String,
    pub title: String,
    pub folder: String,
    pub pages: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub orientation: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub template: String,
    pub native_pages: String,
    /// The author of initialized native page records.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author_uuid: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub page_ids: Vec<String>,
    #[serde(deserialize_with = "create_result")]
    pub result: CreateResult,
    pub files: Vec<UploadFile>,
}
impl Evidence {
    pub fn is_notebook(&self) -> bool {
        self.file_type == FILE_TYPE_NOTEBOOK
    }
}
/// Reads a recorded result whose fields may be absent.
fn create_result<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<CreateResult, D::Error> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Recorded {
        state: UpdateState,
        id: String,
        document_hash: String,
        root_hash: String,
        generation: i64,
        uploaded: Vec<String>,
    }
    let recorded = Recorded::deserialize(deserializer)?;
    Ok(CreateResult {
        state: recorded.state,
        id: recorded.id,
        document_hash: recorded.document_hash,
        root_hash: recorded.root_hash,
        generation: recorded.generation,
        uploaded: recorded.uploaded,
    })
}
pub struct Options<'a> {
    pub title: &'a str,
    pub folder: &'a str,
    pub evidence: &'a Path,
    pub initialize_pages: bool,
}
pub struct CreateOptions<'a> {
    pub title: &'a str,
    pub folder: &'a str,
    pub pages: usize,
    pub orientation: &'a str,
    pub template: &'a str,
    pub evidence: &'a Path,
}
pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
pub fn page_order(pages: usize) -> Result<Vec<String>> {
    if !(1..=816).contains(&pages) {
        return Err(message(format!(
            "--initialize-pages supports PDFs of 1 to 816 pages, the longest native page order verified from tablet-initialized documents; this PDF has {pages}"
        )));
    }
    let mut order = Vec::new();
    for (marker, prefix, count) in [("", "", 325), ("nna", "nn", 312), ("nnnaa", "nnna", 177)] {
        if !marker.is_empty() {
            order.push(marker.to_string());
        }
        for i in 26..26 + count {
            order.push(format!(
                "{prefix}{}{}",
                char::from(b'a' + (i / 26) as u8),
                char::from(b'a' + (i % 26) as u8)
            ));
        }
    }
    order.truncate(pages);
    Ok(order)
}
pub fn files(id: &str, pdf: Vec<u8>, evidence: &Evidence) -> Result<Vec<FileUpdate>> {
    validate_native_pages(evidence, id)?;
    let now = now_millis().to_string();
    let metadata = json!({"type":"DocumentType","visibleName":evidence.title,"parent":evidence.folder,"deleted":false,"pinned":false,"createdTime":now,"lastModified":now,"lastOpened":"0","lastOpenedPage":0});
    let mut content = json!({"fileType":"pdf","formatVersion":1,"pageCount":evidence.pages,"originalPageCount":evidence.pages,"pages":null,"sizeInBytes":pdf.len().to_string(),"coverPageNumber":-1,"documentMetadata":{},"extraMetadata":{},"fontName":"","lineHeight":-1,"margins":125,"orientation":"portrait","textAlignment":"justify","textScale":1,"zoomMode":"bestFit","tags":[],"pageTags":[]});
    let initialized = evidence.native_pages == INITIALIZED;
    if initialized {
        let order = page_order(evidence.pages)?;
        let rows=evidence.page_ids.iter().enumerate().map(|(i,id)|json!({"id":id,"idx":{"timestamp":"1:2","value":order[i]},"redir":{"timestamp":"1:2","value":i},"template":{"timestamp":"1:2","value":"Blank"}})).collect::<Vec<_>>();
        content["formatVersion"] = json!(2);
        content["cPages"] = json!({"original":{"timestamp":"1:1","value":evidence.pages},"pages":rows,"uuids":[{"first":evidence.author_uuid,"second":1}]});
        let object = content.as_object_mut().expect("constructed content object");
        object.remove("pages");
        object.remove("originalPageCount");
    }
    Ok(vec![
        FileUpdate {
            name: format!("{id}.pdf"),
            data: pdf,
        },
        FileUpdate {
            name: format!("{id}.pagedata"),
            data: if initialized { "Blank\n" } else { "\n" }
                .repeat(evidence.pages)
                .into_bytes(),
        },
        FileUpdate {
            name: format!("{id}.metadata"),
            data: json::compact(&metadata)?,
        },
        FileUpdate {
            name: format!("{id}.content"),
            data: json::compact(&content)?,
        },
    ])
}
pub fn notebook_files(id: &str, evidence: &Evidence) -> Result<Vec<FileUpdate>> {
    if !evidence.is_notebook() || evidence.native_pages != INITIALIZED {
        return Err(message(
            "native notebook creation requires file_type \"notebook\" and initialized pages",
        ));
    }
    if !["portrait", "landscape"].contains(&evidence.orientation.as_str()) {
        return Err(message(format!(
            "unsupported orientation {:?} (choose from: portrait, landscape)",
            evidence.orientation
        )));
    }
    validation::template(&evidence.template).map_err(message)?;
    validate_native_pages(evidence, id)?;
    let order = page_order(evidence.pages)?;
    let now = now_millis().to_string();
    let metadata = json!({
        "type": "DocumentType",
        "visibleName": evidence.title,
        "parent": evidence.folder,
        "deleted": false,
        "pinned": false,
        "createdTime": now,
        "lastModified": now,
        "lastOpened": "0",
        "lastOpenedPage": 0
    });
    let rows = evidence
        .page_ids
        .iter()
        .enumerate()
        .map(|(i, page_id)| {
            json!({
                "id": page_id,
                "idx": {"timestamp": "1:2", "value": order[i]},
                "template": {"timestamp": "1:2", "value": evidence.template}
            })
        })
        .collect::<Vec<_>>();
    let content = json!({
        "cPages": {
            "lastOpened": {"timestamp": "0:0", "value": ""},
            "original": {"timestamp": "0:0", "value": -1},
            "pages": rows,
            "uuids": [{"first": evidence.author_uuid, "second": 1}]
        },
        "coverPageNumber": -1,
        "documentMetadata": {},
        "extraMetadata": {},
        "fileType": FILE_TYPE_NOTEBOOK,
        "fontName": "",
        "formatVersion": 2,
        "lineHeight": -1,
        "margins": 125,
        "orientation": evidence.orientation,
        "pageCount": evidence.pages,
        "pageTags": [],
        "sizeInBytes": "0",
        "tags": [],
        "textAlignment": "justify",
        "textScale": 1,
        "zoomMode": "bestFit"
    });
    Ok(vec![
        FileUpdate {
            name: format!("{id}.pagedata"),
            data: format!("{}\n", evidence.template)
                .repeat(evidence.pages)
                .into_bytes(),
        },
        FileUpdate {
            name: format!("{id}.metadata"),
            data: json::compact(&metadata)?,
        },
        FileUpdate {
            name: format!("{id}.content"),
            data: json::compact(&content)?,
        },
    ])
}
pub async fn preflight(library: &Library, title: &str, folder: &str) -> Result<RootState> {
    let (root, manifest) = snapshot::root(library)
        .await
        .context("reading upload root snapshot")?;
    let mut metadata = HashMap::new();
    for entry in manifest.entries.iter().filter(|e| e.id != ".") {
        let files = library
            .fresh_manifest(&entry.hash, &format!("{}.docSchema", entry.id))
            .await
            .context(format!("reading upload preflight item {}", entry.id))?;
        let meta = files
            .find(&format!("{}.metadata", entry.id))
            .ok_or_else(|| {
                message(format!(
                    "upload preflight item {} has no metadata",
                    entry.id
                ))
            })?;
        let bytes = library.fresh(&meta.hash, &meta.id).await?;
        let item: ItemMetadata = library::decode(&bytes).context("reading upload metadata")?;
        if !item.deleted && item.parent == folder && item.visible_name == title {
            return Err(message(format!(
                "title {title:?} already exists in destination folder ({}); choose a distinct title",
                entry.id
            )));
        }
        metadata.insert(entry.id.clone(), item);
    }
    let mut current = folder;
    let mut seen = HashSet::new();
    while !current.is_empty() {
        if !seen.insert(current) {
            return Err(message(format!(
                "destination folder {folder} has a cycle in its parent chain"
            )));
        }
        let described = if current == folder {
            format!("destination folder {folder}")
        } else {
            format!("destination folder {folder} ancestor {current}")
        };
        let item = metadata.get(current).ok_or_else(|| {
            let text = format!("{described} not found");
            Error::Context(format!("{text}: item not found"), Box::new(missing(text)))
        })?;
        if current == folder && item.item_type != "CollectionType" {
            return Err(message(format!("{described} is not a collection")));
        }
        if item.deleted || item.parent == "trash" {
            return Err(message(format!(
                "destination folder {folder} is deleted or in trash"
            )));
        }
        if item.item_type != "CollectionType" {
            return Err(message(format!("{described} is not a collection")));
        }
        current = &item.parent;
    }
    Ok(root)
}
pub fn write_evidence(path: &Path, evidence: &Evidence, exclusive: bool) -> Result<()> {
    let bytes = json::pretty(evidence)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if exclusive {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(path)
            .context(format!("creating upload evidence: open {}", path.display()))?;
        file.write_all(&bytes).context("writing upload evidence")?;
        file.sync_all().context("syncing upload evidence")?;
    } else {
        // Recovery evidence stays readable by its owner only.
        let mut file = tempfile::Builder::new()
            .prefix(".remarkable-upload-")
            .suffix(".json")
            .tempfile_in(parent)
            .context("creating upload evidence")?;
        file.write_all(&bytes).context("writing upload evidence")?;
        file.as_file()
            .sync_all()
            .context("syncing upload evidence")?;
        file.persist(path)
            .map_err(|e| e.error)
            .context("publishing upload evidence")?;
    }
    // Windows has no directory flush.
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|directory| directory.sync_all())
        .context("syncing evidence directory")?;
    Ok(())
}
pub fn read_evidence(path: &Path) -> Result<Evidence> {
    let data = read_file(path).context("reading upload evidence")?;
    let evidence: Evidence = library::decode(&data).context("decoding upload evidence")?;
    validate_evidence(&evidence)?;
    Ok(evidence)
}
pub fn validate_evidence(e: &Evidence) -> Result<()> {
    let valid_hash = |s: &str| hex::decode(s).is_ok_and(|v| v.len() == 32);
    let expected_suffixes: &[&str] = match e.file_type.as_str() {
        "" | FILE_TYPE_PDF => {
            if !e.orientation.is_empty() || !e.template.is_empty() {
                return Err(message(
                    "upload evidence records notebook fields for a PDF document",
                ));
            }
            &[".pdf", ".content", ".metadata", ".pagedata"]
        }
        FILE_TYPE_NOTEBOOK => {
            if e.native_pages != INITIALIZED {
                return Err(message(
                    "notebook evidence requires initialized native pages",
                ));
            }
            if !["portrait", "landscape"].contains(&e.orientation.as_str()) {
                return Err(message(format!(
                    "notebook evidence has invalid orientation {:?}",
                    e.orientation
                )));
            }
            if validation::template(&e.template).is_err() {
                return Err(message(format!(
                    "notebook evidence has invalid template {:?}",
                    e.template
                )));
            }
            &[".content", ".metadata", ".pagedata"]
        }
        other => {
            return Err(message(format!(
                "upload evidence has unknown file_type {other:?}"
            )));
        }
    };
    if e.version != 1
        || validation::uuid(&e.result.id).is_err()
        || e.pages < 1
        || e.files.len() != expected_suffixes.len()
        || !valid_hash(&e.result.document_hash)
    {
        return Err(message(
            "upload evidence has incomplete or invalid recovery identity",
        ));
    }
    let mut seen = HashSet::new();
    for file in &e.files {
        let suffix = file.name.strip_prefix(&e.result.id).unwrap_or("");
        if !expected_suffixes.contains(&suffix)
            || !seen.insert(suffix)
            || file.size < 0
            || !valid_hash(&file.sha256)
        {
            return Err(message(format!(
                "invalid upload evidence file {:?}",
                file.name
            )));
        }
    }
    validate_native_pages(e, &e.result.id)
}
fn validate_native_pages(e: &Evidence, document_id: &str) -> Result<()> {
    if e.pages == 0 {
        return Err(message("upload requires at least one PDF page"));
    }
    match e.native_pages.as_str() {
        PENDING if e.page_ids.is_empty() && e.author_uuid.is_empty() => {}
        PENDING => {
            return Err(message(format!(
                "upload evidence records native identities for {PENDING} pages"
            )));
        }
        INITIALIZED => {
            page_order(e.pages)?;
            if validation::uuid(&e.author_uuid).is_err() || e.author_uuid == document_id {
                return Err(message(
                    "upload evidence has missing or invalid author UUID",
                ));
            }
            if e.page_ids.len() != e.pages {
                return Err(message(format!(
                    "upload evidence records {} native page IDs for {} pages",
                    e.page_ids.len(),
                    e.pages
                )));
            }
            let mut seen = HashSet::from([document_id, e.author_uuid.as_str()]);
            for (index, id) in e.page_ids.iter().enumerate() {
                if validation::uuid(id).is_err() || !seen.insert(id) {
                    return Err(message(format!(
                        "upload evidence native page {index} has a missing, duplicate, or invalid UUID"
                    )));
                }
            }
        }
        state => {
            return Err(message(format!(
                "upload evidence has unknown native_pages {state:?}"
            )));
        }
    }
    Ok(())
}
pub fn print(e: &Evidence, path: &Path, output: &Output, out: &mut dyn Write) -> Result<()> {
    let next = if e.is_notebook() {
        "Run doc inspect --pages, then doc push or doc import without opening the tablet first"
    } else if e.native_pages == INITIALIZED {
        "Run doc inspect --pages, then doc import and doc settings transfer without opening the tablet first"
    } else {
        "Open on tablet, sync, then inspect --pages before doc import"
    };
    let mut pairs = vec![
        ("state", import::state(e.result.state).into()),
        ("document_id", e.result.id.clone()),
        ("title", e.title.clone()),
        ("folder", e.folder.clone()),
        ("pages", e.pages.to_string()),
    ];
    if e.is_notebook() {
        pairs.push(("file_type", e.file_type.clone()));
        pairs.push(("orientation", e.orientation.clone()));
        pairs.push(("template", e.template.clone()));
    }
    pairs.extend([
        ("document_hash", e.result.document_hash.clone()),
        ("root_hash", e.result.root_hash.clone()),
        ("generation", e.result.generation.to_string()),
        ("evidence", path.display().to_string()),
        ("native_pages", e.native_pages.clone()),
        (
            "next_step",
            format!("{next}; use doc upload-check with this evidence before any retry"),
        ),
    ]);
    output.key_values(out, &pairs)?;
    for name in &e.result.uploaded {
        writeln!(out, "uploaded: {name}")?;
    }
    Ok(())
}
struct Creation<'a> {
    id: String,
    root: RootState,
    files: Vec<FileUpdate>,
    evidence_path: &'a Path,
}
async fn commit_creation(
    library: &Library,
    creation: Creation<'_>,
    evidence: &mut Evidence,
    output: &Output,
    out: &mut dyn Write,
    commit: &crate::runtime::CommitProgress,
) -> Result<()> {
    let Creation {
        id,
        root,
        files,
        evidence_path,
    } = creation;
    evidence.result = CreateResult {
        id: id.clone(),
        generation: root.generation,
        ..Default::default()
    };
    evidence.files = files
        .iter()
        .map(|f| UploadFile {
            name: f.name.clone(),
            sha256: content_hash(&f.data),
            size: f.data.len() as i64,
        })
        .collect();
    write_evidence(evidence_path, evidence, true)?;
    let result = library
        .client()
        .create_document_with_progress(
            &CreateDocumentOptions {
                id,
                expected_root: root,
                files,
            },
            &mut |progress| {
                commit.set(progress.state);
                evidence.result = progress;
                write_evidence(evidence_path, evidence, false)
                    .and_then(|_| print(evidence, evidence_path, output, out))
                    .map_err(|e| match e {
                        Error::Io(e) => remarkable_cloud::Error::Io(e),
                        e => remarkable_cloud::Error::Message(e.to_string()),
                    })
            },
        )
        .await;
    let error = match result {
        Ok(result) => {
            evidence.result = result;
            None
        }
        Err(failure) => {
            evidence.result = failure.progress;
            evidence.result.state = settled(evidence.result.state, &failure.error);
            Some(Error::from(failure.error))
        }
    };
    commit.set(evidence.result.state);
    let persist = write_evidence(evidence_path, evidence, false);
    let print = if error.is_some() {
        print(evidence, evidence_path, output, out)
    } else {
        Ok(())
    };
    let final_error = match (persist, print) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
        (Err(a), Err(b)) => Err(Error::Multiple(vec![a, b])),
    };
    import::finish(evidence.result.state, error, final_error)
}
pub async fn create(
    library: &Library,
    options: CreateOptions<'_>,
    output: &Output,
    out: &mut dyn Write,
    commit: &crate::runtime::CommitProgress,
) -> Result<()> {
    page_order(options.pages)?;
    let orientation = validation::orientation(options.orientation).map_err(message)?;
    let template = validation::template(options.template).map_err(message)?;
    let mut evidence = Evidence {
        version: 1,
        file_type: FILE_TYPE_NOTEBOOK.into(),
        title: options.title.into(),
        folder: options.folder.into(),
        pages: options.pages,
        orientation,
        template,
        native_pages: INITIALIZED.into(),
        author_uuid: uuid::Uuid::new_v4().to_string(),
        page_ids: (0..options.pages)
            .map(|_| uuid::Uuid::new_v4().to_string())
            .collect(),
        result: CreateResult::default(),
        files: vec![],
    };
    let root = preflight(library, options.title, options.folder).await?;
    let id = uuid::Uuid::new_v4().to_string();
    let files = notebook_files(&id, &evidence)?;
    commit_creation(
        library,
        Creation {
            id,
            root,
            files,
            evidence_path: options.evidence,
        },
        &mut evidence,
        output,
        out,
        commit,
    )
    .await
}
pub async fn upload(
    library: &Library,
    path: &Path,
    options: Options<'_>,
    output: &Output,
    out: &mut dyn Write,
    commit: &crate::runtime::CommitProgress,
) -> Result<()> {
    let pdf = read_file(path).context("reading upload PDF")?;
    crate::pdfium::prepare()?;
    let pages = remarkable_render::Document::from_bytes(pdf.clone())
        .context("validating upload PDF")?
        .num_pages();
    if pages == 0 {
        return Err(message("upload PDF has no pages"));
    }
    if options.initialize_pages {
        page_order(pages)?;
    }
    let mut evidence = Evidence {
        version: 1,
        file_type: String::new(),
        title: options.title.into(),
        folder: options.folder.into(),
        pages,
        orientation: String::new(),
        template: String::new(),
        native_pages: if options.initialize_pages {
            INITIALIZED
        } else {
            PENDING
        }
        .into(),
        author_uuid: if options.initialize_pages {
            uuid::Uuid::new_v4().to_string()
        } else {
            String::new()
        },
        page_ids: if options.initialize_pages {
            (0..pages)
                .map(|_| uuid::Uuid::new_v4().to_string())
                .collect()
        } else {
            vec![]
        },
        result: CreateResult::default(),
        files: vec![],
    };
    let root = preflight(library, options.title, options.folder).await?;
    let id = uuid::Uuid::new_v4().to_string();
    let files = files(&id, pdf, &evidence)?;
    commit_creation(
        library,
        Creation {
            id,
            root,
            files,
            evidence_path: options.evidence,
        },
        &mut evidence,
        output,
        out,
        commit,
    )
    .await
}
/// Compares freshly downloaded content with the identities recorded before the commit.
pub fn check_identity(e: &Evidence, bytes: &[u8]) -> Result<()> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Author {
        first: String,
        second: i64,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct PageDetails {
        template: Option<library::Register<String>>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Authors {
        uuids: Vec<Author>,
        pages: Vec<PageDetails>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Native {
        c_pages: Authors,
        orientation: String,
    }
    let content: library::Content = library::decode(bytes).context("decoding uploaded content")?;
    let native: Native = library::decode(bytes).context("decoding native author identity")?;
    if !matches!(native.c_pages.uuids.as_slice(), [author] if author.first == e.author_uuid && author.second == 1)
    {
        return Err(message("upload recovery native author identity differs"));
    }
    if e.is_notebook() {
        if content.file_type != FILE_TYPE_NOTEBOOK {
            return Err(message("upload recovery notebook fileType differs"));
        }
        if native.orientation != e.orientation {
            return Err(message("upload recovery notebook orientation differs"));
        }
    }
    let pages = &content.c_pages.pages;
    if !content.pages.is_empty()
        || usize::try_from(content.page_count) != Ok(e.pages)
        || pages.len() != e.page_ids.len()
    {
        return Err(message(format!(
            "upload recovery native page identity differs: {} native pages for {} recorded page IDs",
            pages.len(),
            e.page_ids.len()
        )));
    }
    for (index, (page, id)) in pages.iter().zip(&e.page_ids).enumerate() {
        let valid = if e.is_notebook() {
            let template_ok = native
                .c_pages
                .pages
                .get(index)
                .and_then(|p| p.template.as_ref())
                .is_some_and(|t| t.value == e.template);
            page.id == *id && page.redir.is_none() && page.deleted.is_none() && template_ok
        } else {
            let redirected = page
                .redir
                .as_ref()
                .is_some_and(|redir| usize::try_from(redir.value) == Ok(index));
            page.id == *id && redirected && page.deleted.is_none()
        };
        if !valid {
            return Err(message(format!(
                "upload recovery native page identity differs at page {index}"
            )));
        }
    }
    Ok(())
}
/// Confirms a recorded upload through fresh reads only.
pub async fn check(library: &Library, e: &mut Evidence) -> Result<()> {
    let (root, manifest) = snapshot::root(library).await?;
    let id = e.result.id.clone();
    let entry = manifest.find(&id).ok_or_else(|| {
        missing(format!(
            "upload UUID {id} is absent from the current root snapshot; retain evidence and inspect before retrying"
        ))
    })?;
    if entry.hash != e.result.document_hash {
        return Err(message(format!(
            "upload UUID {id} has a changed document hash; inspect it before retrying"
        )));
    }
    let files = library
        .fresh_manifest(&entry.hash, &format!("{id}.docSchema"))
        .await?;
    if files.entries.len() != e.files.len() {
        return Err(message("upload recovery file set differs"));
    }
    for file in &e.files {
        let entry = files
            .find(&file.name)
            .filter(|entry| entry.hash == file.sha256 && entry.size == file.size)
            .ok_or_else(|| {
                message(format!(
                    "upload recovery file association differs: {}",
                    file.name
                ))
            })?;
        let data = library.fresh(&entry.hash, &entry.id).await?;
        if content_hash(&data) != file.sha256 || data.len() as i64 != file.size {
            return Err(message(format!(
                "fresh upload recovery bytes differ: {}",
                file.name
            )));
        }
        if file.name == format!("{id}.content") && e.native_pages == INITIALIZED {
            check_identity(e, &data)?;
        }
    }
    if library.root_state().await? != root {
        return Err(message(
            "cloud root changed during recovery; run upload-check again",
        ));
    }
    e.result.state = UpdateState::Verified;
    Ok(())
}
