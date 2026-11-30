use crate::{
    error::{Result, ResultExt, message},
    json,
    library::Library,
    output::Output,
    snapshot,
};
use remarkable_cloud::{RootState, content_hash};
use serde::Serialize;
use std::{io::Write, path::Path};

/// One preserved file: its cloud address and the digest of the downloaded bytes.
#[derive(Serialize)]
struct ArchiveFile {
    name: String,
    hash: String,
    sha256: String,
    size: usize,
}

/// The `evidence/snapshot.json` record of an archive.
#[derive(Serialize)]
struct Evidence<'a> {
    format_version: u32,
    document_id: &'a str,
    document_hash: &'a str,
    root: &'a RootState,
    manifest_sha256: &'a str,
    files: &'a [ArchiveFile],
}

pub async fn archive(
    library: &Library,
    query: &str,
    path: &Path,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => {
            return Err(message(format!(
                "archive output already exists: {}",
                path.display()
            )));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).context("checking archive output"),
    }
    let item = library
        .resolve(query)
        .await
        .context("resolving archive source")?;
    if !item.is_document() {
        return Err(message(format!(
            "archive source {} is not a document",
            item.id
        )));
    }
    let (root, manifest) = snapshot::root(library).await?;
    if !manifest.find(&item.id).is_some_and(|e| e.hash == item.hash) {
        return Err(message(
            "archive source changed during resolution or has no document manifest",
        ));
    }
    let document = snapshot::read_files(library, &manifest, &item.id).await?;
    if !document.complete() {
        return Err(message(
            "archive source has no complete content and metadata entries",
        ));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Archives hold private documents, so they stay readable by their owner only.
    let mut temp = tempfile::Builder::new()
        .prefix(".remarkable-archive-")
        .suffix(".zip")
        .tempfile_in(parent)
        .context("creating temporary archive")?;
    let mut zip = zip::ZipWriter::new(temp.as_file_mut());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let mut files = Vec::new();
    let mut rows = Vec::new();
    for entry in &document.manifest.entries {
        let bytes = &document.files[&entry.id];
        let sha = content_hash(bytes);
        zip.start_file(format!("files/{}", entry.id), options)?;
        zip.write_all(bytes)?;
        rows.push(vec![
            entry.id.clone(),
            entry.hash.clone(),
            sha.clone(),
            bytes.len().to_string(),
        ]);
        files.push(ArchiveFile {
            name: entry.id.clone(),
            hash: entry.hash.clone(),
            sha256: sha,
            size: bytes.len(),
        });
    }
    zip.start_file("evidence/document.docSchema", options)?;
    zip.write_all(&document.manifest_bytes)?;
    let hash = content_hash(&document.manifest_bytes);
    zip.start_file("evidence/snapshot.json", options)?;
    zip.write_all(&json::pretty(&Evidence {
        format_version: 1,
        document_id: &item.id,
        document_hash: &item.hash,
        root: &root,
        manifest_sha256: &hash,
        files: &files,
    })?)?;
    zip.finish()?;
    if library.root_state().await? != root {
        return Err(message(
            "cloud source changed during archive export; retry from a fresh snapshot",
        ));
    }
    temp.as_file().sync_all().context("syncing archive")?;
    let temp = temp.into_temp_path();
    std::fs::hard_link(&temp, path).context("publishing archive without replacement")?;
    output.key_values(
        out,
        &[
            ("state", "verified".into()),
            ("output", path.display().to_string()),
            ("document_id", item.id.clone()),
            ("document_hash", item.hash.clone()),
            ("root_hash", root.hash),
            ("generation", root.generation.to_string()),
            ("manifest_sha256", hash),
        ],
    )?;
    output.table(out, &["NAME", "HASH", "SHA256", "BYTES"], &rows)?;
    Ok(())
}
