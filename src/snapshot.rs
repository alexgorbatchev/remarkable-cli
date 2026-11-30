use crate::{
    error::{Result, ResultExt, message},
    json,
    library::{Library, manifest_from, missing},
    validation,
};
use remarkable_cloud::{Manifest, RootState, content_hash, encode_cloud_manifest};
use std::collections::{BTreeMap, HashSet};
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub id: String,
    pub hash: String,
    pub manifest: Manifest,
    pub manifest_bytes: Vec<u8>,
    pub files: BTreeMap<String, Vec<u8>>,
}
impl Snapshot {
    /// Whether the document has both the content and metadata files.
    pub fn complete(&self) -> bool {
        [".content", ".metadata"]
            .iter()
            .all(|suffix| self.files.contains_key(&format!("{}{suffix}", self.id)))
    }
}
async fn root_bytes(library: &Library) -> Result<(RootState, Vec<u8>)> {
    let root = library.root_state().await?;
    let bytes = library
        .fresh(&root.hash, "root.docSchema")
        .await
        .context("reading fresh root manifest")?;
    Ok((root, bytes))
}
/// A fresh, verified root snapshot.
pub async fn root(library: &Library) -> Result<(RootState, Manifest)> {
    let (root, bytes) = root_bytes(library).await?;
    let manifest = manifest_from(&root.hash, &bytes)?;
    Ok((root, manifest))
}
/// A root snapshot for settings transfers, which need a byte-hashed root.
pub async fn settings_root(library: &Library) -> Result<(RootState, Manifest)> {
    let (root, bytes) = root_bytes(library).await?;
    if content_hash(&bytes) != root.hash {
        return Err(message("root manifest hash mismatch"));
    }
    let manifest = manifest_from(&root.hash, &bytes)?;
    let mut seen = HashSet::new();
    if let Some(entry) = manifest.entries.iter().find(|e| !seen.insert(&e.id)) {
        return Err(message(format!("duplicate root entry {}", entry.id)));
    }
    Ok((root, manifest))
}
pub fn validate_manifest(manifest: &Manifest) -> Result<()> {
    let mut seen = HashSet::new();
    for entry in &manifest.entries {
        if !validation::safe_native_path(&entry.id)
            || entry.size < 0
            || hex::decode(&entry.hash).map_or(true, |v| v.len() != 32)
            || !seen.insert(&entry.id)
        {
            return Err(message(format!(
                "invalid or duplicate native manifest entry {:?}",
                entry.id
            )));
        }
    }
    if encode_cloud_manifest(&manifest.entries, false)?.hash != manifest.hash {
        return Err(message("document manifest hash mismatch"));
    }
    Ok(())
}
/// Downloads and verifies every file of a document in a root snapshot.
pub async fn read_files(library: &Library, root: &Manifest, id: &str) -> Result<Snapshot> {
    let entry = root
        .find(id)
        .ok_or_else(|| missing(format!("document {id} is missing from root")))?;
    let bytes = library
        .fresh(&entry.hash, &format!("{id}.docSchema"))
        .await
        .context("reading fresh document manifest")?;
    let manifest = manifest_from(&entry.hash, &bytes)?;
    validate_manifest(&manifest)?;
    let mut files = BTreeMap::new();
    for entry in &manifest.entries {
        let data = library
            .fresh(&entry.hash, &entry.id)
            .await
            .context(format!("downloading native file {:?}", entry.id))?;
        if content_hash(&data) != entry.hash || data.len() as i64 != entry.size {
            return Err(message(format!(
                "native file {:?} hash or size mismatch",
                entry.id
            )));
        }
        files.insert(entry.id.clone(), data);
    }
    Ok(Snapshot {
        id: id.into(),
        hash: entry.hash.clone(),
        manifest,
        manifest_bytes: bytes,
        files,
    })
}
/// Like [`read_files`], for an item that must be a complete document.
pub async fn read(library: &Library, root: &Manifest, id: &str) -> Result<Snapshot> {
    let snapshot = read_files(library, root, id).await?;
    if !snapshot.complete() {
        return Err(message(format!("document {id} needs content and metadata")));
    }
    let metadata = json::object(&snapshot.files[&format!("{id}.metadata")])
        .context("invalid document metadata")?;
    if json::value(&metadata, "type")? != "DocumentType" {
        return Err(message(format!("{id} is not a document")));
    }
    Ok(snapshot)
}
pub async fn verify(
    library: &Library,
    root: &Manifest,
    before: &Snapshot,
    content: Option<&[u8]>,
) -> Result<Snapshot> {
    if content.is_none() && !root.find(&before.id).is_some_and(|e| e.hash == before.hash) {
        return Err(message("source document changed during transfer"));
    }
    let current = read(library, root, &before.id).await?;
    if current.manifest.entries.len() != before.manifest.entries.len() {
        return Err(message("document file set changed"));
    }
    for entry in &before.manifest.entries {
        let wanted = if entry.id == format!("{}.content", before.id) {
            content.unwrap_or(&before.files[&entry.id])
        } else {
            &before.files[&entry.id]
        };
        if !current.manifest.find(&entry.id).is_some_and(|e| {
            e.hash == content_hash(wanted)
                && e.size == wanted.len() as i64
                && e.entry_type == entry.entry_type
                && e.subfiles == entry.subfiles
        }) || current.files[&entry.id] != wanted
        {
            return Err(message(format!(
                "document preservation verification failed for {}",
                entry.id
            )));
        }
    }
    Ok(current)
}
pub async fn guard(library: &Library, expected: &RootState) -> Result<()> {
    if library.root_state().await? != *expected {
        return Err(message(
            "cloud root changed during preservation verification",
        ));
    }
    Ok(())
}
