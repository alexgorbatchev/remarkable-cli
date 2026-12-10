//! Verified, cached reads of one cloud library snapshot.
//!
//! Every listing, resolution and document read goes through this module, so
//! cached and downloaded bytes are always checked against their content
//! address. Writes stay in `remarkable_cloud`.
use crate::error::{Error, Result, ResultExt, message};
use futures_util::{StreamExt, stream};
use remarkable_cloud::{
    AmbiguousNameError, Client, ErrorKind, ItemMetadata, Manifest, RootState, SchemaEntry,
    ambiguous_candidates, content_hash, encode_cloud_manifest, parse_manifest,
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Write,
    ops::Deref,
    path::{Path, PathBuf},
};

const ROOT: &str = "root.docSchema";
const MAX_BLOB: u64 = 512 * 1024 * 1024;

pub fn missing(text: impl Into<String>) -> Error {
    remarkable_cloud::Error::Domain {
        kind: ErrorKind::ItemNotFound,
        message: text.into(),
    }
    .into()
}
fn schema(text: impl Into<String>) -> Error {
    remarkable_cloud::Error::Domain {
        kind: ErrorKind::InvalidSchema,
        message: text.into(),
    }
    .into()
}

pub(crate) fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Checks bytes against their content address. Document schemas and version 3
/// roots hash their ordered entry hashes; everything else hashes its own bytes.
pub fn verify_blob(hash: &str, filename: &str, data: &[u8]) -> Result<()> {
    let child_hashed =
        filename.ends_with(".docSchema") && (filename != ROOT || data.starts_with(b"3\n"));
    let actual = if child_hashed {
        encode_cloud_manifest(&manifest_from(hash, data)?.entries, false)
            .map_err(Error::from)
            .context("verify document manifest")?
            .hash
    } else {
        content_hash(data)
    };
    if actual == hash {
        Ok(())
    } else {
        Err(schema("blob checksum mismatch"))
    }
}

pub fn manifest_from(hash: &str, data: &[u8]) -> Result<Manifest> {
    let text = std::str::from_utf8(data).map_err(|error| schema(error.to_string()))?;
    Ok(parse_manifest(text, hash)?)
}

/// Decodes JSON that may hold nulls where a value is expected; a null leaves the
/// field at its default, and the last of several duplicate keys wins.
pub fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    fn without_nulls(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                fields.retain(|_, value| !value.is_null());
                fields.values_mut().for_each(without_nulls);
            }
            serde_json::Value::Array(values) => values.iter_mut().for_each(without_nulls),
            _ => {}
        }
    }
    let text = String::from_utf8_lossy(data);
    let mut value: serde_json::Value = serde_json::from_str(&text)?;
    if value.is_null() {
        value = serde_json::Value::Object(Default::default());
    }
    without_nulls(&mut value);
    Ok(serde_json::from_value(value)?)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Register<T> {
    pub value: T,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CPage {
    pub id: String,
    pub redir: Option<Register<i64>>,
    pub deleted: Option<Register<i64>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CPages {
    pub pages: Vec<CPage>,
}

/// The parts of a `.content` file that browsing and imports read.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Content {
    pub c_pages: CPages,
    pub file_type: String,
    pub page_count: i64,
    pub pages: Vec<String>,
}

impl Content {
    pub fn page_ids(&self) -> Vec<String> {
        if !self.pages.is_empty() {
            return self.pages.clone();
        }
        self.c_pages
            .pages
            .iter()
            .filter(|page| !page.id.is_empty())
            .map(|page| page.id.clone())
            .collect()
    }

    /// The complete initialized page identities an import writes into.
    pub fn import_page_ids(&self) -> Result<Vec<String>> {
        let mut ids = self.pages.clone();
        if !self.c_pages.pages.is_empty() {
            ids.clear();
            for (index, page) in self.c_pages.pages.iter().enumerate() {
                if page.deleted.as_ref().is_some_and(|d| d.value != 0) {
                    return Err(message(format!(
                        "destination page {index} is deleted; page structure is incompatible"
                    )));
                }
                ids.push(page.id.clone());
            }
            if !self.pages.is_empty() && ids != self.pages {
                return Err(message("destination page structures disagree"));
            }
        }
        complete_page_ids(ids, self.page_count)
    }
}

pub fn complete_page_ids(ids: Vec<String>, count: i64) -> Result<Vec<String>> {
    if ids.is_empty() || (count > 0 && usize::try_from(count) != Ok(ids.len())) {
        return Err(message(
            "destination has no complete initialized native page structure",
        ));
    }
    let mut seen = HashSet::new();
    for (index, id) in ids.iter().enumerate() {
        if id.is_empty()
            || id.contains(['/', '\\', ':', '\r', '\n'])
            || id == "."
            || id == ".."
            || !seen.insert(id.as_str())
        {
            return Err(message(format!(
                "destination page {index} has missing, duplicate, or invalid native ID"
            )));
        }
    }
    Ok(ids)
}

/// A listed cloud item and, outside flattened roots, its verified manifest.
#[derive(Clone, Debug)]
pub struct Item {
    inner: remarkable_cloud::Item,
    manifest: Option<Manifest>,
}
impl Deref for Item {
    type Target = remarkable_cloud::Item;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl Item {
    pub fn new(inner: remarkable_cloud::Item) -> Self {
        Self {
            inner,
            manifest: None,
        }
    }
}

#[derive(Clone)]
pub struct Library {
    client: Client,
    cache: Option<PathBuf>,
}

impl Library {
    /// `client` must not cache on its own; `cache` is the directory holding `blobs/`.
    pub fn new(client: Client, cache: Option<PathBuf>) -> Self {
        Self { client, cache }
    }
    pub fn client(&self) -> &Client {
        &self.client
    }

    pub async fn root_state(&self) -> Result<RootState> {
        Ok(self.client.get_root_state().await?)
    }

    /// Downloads and verifies bytes without reading or writing the cache.
    pub async fn fresh(&self, hash: &str, filename: &str) -> Result<Vec<u8>> {
        if !valid_hash(hash) {
            return Err(schema("expected a lowercase SHA-256 hash"));
        }
        let data = self.client.get_blob_fresh(hash, filename).await?;
        verify_blob(hash, filename, &data)?;
        Ok(data)
    }

    /// Reads verified bytes through the cache; a corrupt entry is replaced.
    pub async fn blob(&self, hash: &str, filename: &str) -> Result<Vec<u8>> {
        if !valid_hash(hash) {
            return Err(schema("expected a lowercase SHA-256 hash"));
        }
        let Some(cache) = &self.cache else {
            return self.fresh(hash, filename).await;
        };
        let directory = cache.join("blobs");
        let path = directory.join(hash);
        match read_cached(&path) {
            Ok(data) if verify_blob(hash, filename, &data).is_ok() => return Ok(data),
            Ok(_) => match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(Error::from(error).context("remove corrupt cache entry"));
                }
                _ => {}
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(Error::from(error).context("read cached blob")),
        }
        let data = self.fresh(hash, filename).await?;
        write_cached(cache, &directory, &path, &data).context("cache downloaded blob")?;
        Ok(data)
    }

    pub async fn manifest(&self, hash: &str, filename: &str) -> Result<Manifest> {
        manifest_from(hash, &self.blob(hash, filename).await?)
    }
    pub async fn fresh_manifest(&self, hash: &str, filename: &str) -> Result<Manifest> {
        manifest_from(hash, &self.fresh(hash, filename).await?)
    }
    pub async fn root_manifest(&self) -> Result<Manifest> {
        let root = self.root_state().await?;
        self.manifest(&root.hash, ROOT)
            .await
            .context("get root manifest")
    }

    async fn metadata(&self, hash: &str, filename: &str) -> Result<ItemMetadata> {
        let data = self
            .blob(hash, filename)
            .await
            .context(format!("get metadata {filename}"))?;
        decode(&data).context(format!("decode metadata {filename}"))
    }

    async fn item(&self, entry: SchemaEntry) -> Result<Item> {
        let manifest = self
            .manifest(&entry.hash, &format!("{}.docSchema", entry.id))
            .await
            .context(format!("get item {} manifest", entry.id))?;
        let mut metadata = match manifest.find_suffix(".metadata") {
            Some(entry) => self.metadata(&entry.hash, &entry.id).await?,
            None => ItemMetadata::default(),
        };
        if metadata.visible_name.is_empty() {
            metadata.visible_name = entry.id.clone();
        }
        Ok(Item {
            inner: remarkable_cloud::Item::new(
                entry.id,
                entry.hash,
                metadata,
                manifest.entries.clone(),
            ),
            manifest: Some(manifest),
        })
    }

    /// Lists every item of one root snapshot, including deleted and trashed ones.
    async fn all_items(&self, root: &Manifest) -> Result<Vec<Item>> {
        let entries: Vec<_> = root
            .entries
            .iter()
            .filter(|entry| entry.id != ".")
            .cloned()
            .collect();
        if flat(root) {
            return self.flat_items(entries).await;
        }
        let results: Vec<_> = stream::iter(entries)
            .map(|entry| self.item(entry))
            .buffered(16)
            .collect()
            .await;
        let mut items = Vec::new();
        let mut failures = Vec::new();
        for result in results {
            match result {
                Ok(item) => items.push(item),
                Err(error) => failures.push(error),
            }
        }
        match failures.len() {
            0 => Ok(items),
            1 => Err(failures.remove(0)),
            _ => Err(Error::Multiple(failures)),
        }
    }

    /// A flattened root lists each item's files directly instead of its schema.
    async fn flat_items(&self, entries: Vec<SchemaEntry>) -> Result<Vec<Item>> {
        let mut groups: BTreeMap<String, Vec<SchemaEntry>> = BTreeMap::new();
        for entry in entries {
            let id = entry.id.split(['.', '/']).next().unwrap_or_default();
            groups.entry(id.to_owned()).or_default().push(entry);
        }
        let mut items = Vec::new();
        for (id, entries) in groups {
            let mut metadata = match entries.iter().rfind(|e| e.id.ends_with(".metadata")) {
                Some(entry) => {
                    self.metadata(&entry.hash, &format!("{id}.metadata"))
                        .await?
                }
                None => ItemMetadata::default(),
            };
            if metadata.visible_name.is_empty() {
                metadata.visible_name = id.clone();
            }
            if metadata.item_type.is_empty() {
                metadata.item_type = remarkable_cloud::ITEM_TYPE_DOCUMENT.into();
            }
            let hash = entries
                .iter()
                .rfind(|e| e.id.ends_with(".docSchema") || e.id == id)
                .or_else(|| entries.first())
                .map(|e| e.hash.clone())
                .unwrap_or_default();
            items.push(Item::new(remarkable_cloud::Item::new(
                id, hash, metadata, entries,
            )));
        }
        Ok(items)
    }

    /// Lists live items. Deleted and trashed items and their descendants are excluded.
    pub async fn list(&self) -> Result<Vec<Item>> {
        Ok(live_items(
            self.all_items(&self.root_manifest().await?).await?,
        ))
    }

    /// Finds an exact ID, including deleted items.
    pub async fn resolve_by_id(&self, id: &str) -> Result<Item> {
        let root = self.root_manifest().await?;
        if flat(&root) {
            if let Some(item) = self
                .all_items(&root)
                .await?
                .into_iter()
                .find(|item| item.id == id)
            {
                return Ok(item);
            }
        } else if let Some(entry) = root.find(id).filter(|entry| entry.id != ".") {
            return self.item(entry.clone()).await;
        }
        Err(missing(format!("id {id}")))
    }

    /// Uses one root snapshot: an exact ID, a path for a query containing a
    /// slash, then an exact visible name.
    pub async fn resolve(&self, query: &str) -> Result<Item> {
        let query = query.trim();
        if query.is_empty() {
            return Err(missing("empty query"));
        }
        let root = self.root_manifest().await?;
        let path = query.contains('/');
        if !path
            && !flat(&root)
            && let Some(entry) = root.find(query).filter(|entry| entry.id != ".")
        {
            return self.item(entry.clone()).await;
        }
        let items = self.all_items(&root).await?;
        if let Some(item) = items.iter().find(|item| item.id == query) {
            return Ok(item.clone());
        }
        let items = live_items(items);
        if !path {
            return resolve_name(&items, query);
        }
        match resolve_path(&items, query) {
            Err(error) if error.is_missing_item() => match resolve_name(&items, query) {
                Err(name) if name.is_missing_item() => Err(error),
                result => result,
            },
            result => result,
        }
    }

    pub async fn item_manifest(&self, item: &Item) -> Result<Manifest> {
        if let Some(manifest) = &item.manifest {
            return Ok(manifest.clone());
        }
        if item.hash.is_empty() {
            return Err(missing(format!("missing schema hash for item {}", item.id)));
        }
        self.manifest(&item.hash, &format!("{}.docSchema", item.id))
            .await
    }

    pub async fn content(&self, item: &Item) -> Result<Content> {
        let entry = match item.find_entry_suffix(".content") {
            Some(entry) => Some(entry.clone()),
            None => self
                .item_manifest(item)
                .await
                .context(format!("get manifest for content of {}", item.id))?
                .find_suffix(".content")
                .cloned(),
        };
        let entry = entry
            .ok_or_else(|| missing(format!("content entry not found for item {}", item.id)))?;
        decode(&self.blob(&entry.hash, &entry.id).await?)
            .context(format!("unmarshal content ({})", entry.id))
    }
}

fn read_cached(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BLOB + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BLOB {
        return Err(std::io::Error::other(format!(
            "response exceeds {MAX_BLOB}-byte limit"
        )));
    }
    Ok(data)
}

/// The cache holds private document bytes: directories are 0700 and files 0600.
fn write_cached(
    cache: &Path,
    directory: &Path,
    path: &Path,
    data: &[u8],
) -> std::result::Result<(), Error> {
    for path in [cache, directory] {
        std::fs::create_dir_all(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let mut file = tempfile::Builder::new()
        .prefix(".blob-")
        .tempfile_in(directory)?;
    file.write_all(data)?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn flat(root: &Manifest) -> bool {
    root.entries
        .iter()
        .any(|entry| entry.id != "." && entry.id.contains('.'))
}

/// Excludes deleted or trashed items and their descendants. Missing parents and
/// cycles stay visible so callers can diagnose unreachable items.
pub fn live_items(items: Vec<Item>) -> Vec<Item> {
    let by_id: HashMap<&str, &Item> = items.iter().map(|item| (item.id.as_str(), item)).collect();
    let live: Vec<bool> = items
        .iter()
        .map(|item| {
            let mut seen = HashSet::new();
            let mut current = Some(item);
            while let Some(item) = current {
                if item.metadata.deleted || item.metadata.parent == "trash" {
                    return false;
                }
                if !seen.insert(item.id.as_str()) {
                    break;
                }
                current = by_id.get(item.metadata.parent.as_str()).copied();
            }
            true
        })
        .collect();
    items
        .into_iter()
        .zip(live)
        .filter_map(|(item, live)| live.then_some(item))
        .collect()
}

fn resolve_name(items: &[Item], name: &str) -> Result<Item> {
    let matches: Vec<_> = items
        .iter()
        .filter(|item| item.metadata.visible_name == name)
        .collect();
    choose(items, matches, name, name, || format!("name {name}"))
}

fn resolve_path(items: &[Item], path: &str) -> Result<Item> {
    let cleaned = path.trim().trim_matches('/');
    if cleaned.is_empty() {
        return Err(missing("empty path"));
    }
    let segments: Vec<_> = cleaned.split('/').collect();
    let (last, folders) = segments.split_last().expect("split yields a segment");
    let mut parent = String::new();
    let step = |segment: &str, parent: &str, folder: bool| {
        let matches: Vec<_> = items
            .iter()
            .filter(|item| {
                item.metadata.parent == parent
                    && item.metadata.visible_name == segment
                    && (!folder || item.is_collection())
            })
            .collect();
        choose(items, matches, path, segment, || {
            format!("path segment '{segment}' in '{path}'")
        })
    };
    for segment in folders {
        parent = step(segment, &parent, true)?.id.clone();
    }
    step(last, &parent, false)
}

fn choose(
    items: &[Item],
    matches: Vec<&Item>,
    query: &str,
    name: &str,
    absent: impl Fn() -> String,
) -> Result<Item> {
    match matches.as_slice() {
        [] => Err(missing(absent())),
        [item] => Ok((*item).clone()),
        _ => {
            let inner = |items: &[&Item]| -> Vec<remarkable_cloud::Item> {
                items.iter().map(|item| item.inner.clone()).collect()
            };
            let all: Vec<&Item> = items.iter().collect();
            Err(remarkable_cloud::Error::from(AmbiguousNameError {
                query: query.into(),
                name: name.into(),
                candidates: ambiguous_candidates(&inner(&all), &inner(&matches)),
            })
            .into())
        }
    }
}
