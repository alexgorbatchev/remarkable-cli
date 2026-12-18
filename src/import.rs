use crate::{
    error::{Error, Result, ResultExt, after_commit, message, read_file, settled},
    json,
    library::{Library, valid_hash},
    output::Output,
};
use remarkable_cloud::{FileUpdate, UpdateState, content_hash};
use serde::Deserialize;
use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
};
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageImport {
    pub source: PathBuf,
    pub page: usize,
    #[serde(default)]
    pub expected_sha256: Option<String>,
}
pub fn mapping(path: &Path) -> Result<Vec<PageImport>> {
    let mut rows: Vec<PageImport> =
        json::decode(&read_file(path).context("reading mapping")?).context("decoding mapping")?;
    if rows.is_empty() {
        return Err(message("mapping must contain at least one page"));
    }
    for (index, row) in rows.iter_mut().enumerate() {
        if row.source.as_os_str().is_empty() {
            return Err(message(format!(
                "mapping row {index} requires source and nonnegative page"
            )));
        }
        if let Some(hash) = &row.expected_sha256
            && !valid_hash(hash)
        {
            return Err(message(format!(
                "mapping row {index} expected_sha256 must be 64 lowercase hex characters"
            )));
        }
        if row.source.is_relative() {
            row.source = path.parent().unwrap_or(Path::new(".")).join(&row.source);
        }
    }
    Ok(rows)
}
pub fn empty_native(bytes: &[u8]) -> Result<()> {
    let scene = rmscene::parse(bytes).context("existing native page is incompatible")?;
    for block in scene.blocks {
        match block.data {
            rmscene::BlockData::Migration(_)
            | rmscene::BlockData::Tree(_)
            | rmscene::BlockData::Node(_)
            | rmscene::BlockData::Group(_)
            | rmscene::BlockData::Authors(_)
            | rmscene::BlockData::SceneInfo(_) => {}
            rmscene::BlockData::Page(page)
                if page.text_chars_count == 0 && page.text_lines_count == 0 => {}
            rmscene::BlockData::Page(_) => {
                return Err(message("destination contains existing text"));
            }
            data => {
                return Err(message(format!(
                    "destination contains handwriting, annotations, or unsupported block 0x{:02x}",
                    data.block_type()
                )));
            }
        }
    }
    Ok(())
}
pub async fn import(
    library: &Library,
    id: &str,
    rows: &[PageImport],
    output: &Output,
    out: &mut dyn Write,
    progress: &crate::runtime::CommitProgress,
) -> Result<()> {
    let item = library
        .resolve_by_id(id)
        .await
        .context("resolving destination")?;
    if !item.is_document() {
        return Err(message(format!("destination {id} is not a document")));
    }
    let manifest = library
        .item_manifest(&item)
        .await
        .context("fetching destination manifest")?;
    let ids = library
        .content(&item)
        .await
        .context("fetching destination page structure")?
        .import_page_ids()?;
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut pages = Vec::new();
    let mut failures = Vec::new();
    for row in rows {
        if row.page >= ids.len() || !seen.insert(row.page) {
            failures.push(message(format!(
                "page {} has duplicate or out-of-range mapping",
                row.page
            )));
            continue;
        }
        let page_id = &ids[row.page];
        let source = read_file(&row.source).and_then(|bytes| {
            rmscene::parse(&bytes)?;
            Ok(bytes)
        });
        let bytes = match source {
            Ok(bytes) => bytes,
            Err(error) => {
                failures.push(error.context(format!(
                    "page {} source {}",
                    row.page,
                    row.source.display()
                )));
                continue;
            }
        };
        let result = async {
            let basename = format!("{page_id}.rm");
            let name = format!("{id}/{basename}");
            for entry in &manifest.entries {
                if (entry.id == basename || entry.id.ends_with(&format!("/{basename}")))
                    && entry.id != name
                {
                    return Err(message(format!(
                        "incompatible native page association {}",
                        entry.id
                    )));
                }
            }
            if let Some(expected) = &row.expected_sha256 {
                if !valid_hash(expected) {
                    return Err(message(
                        "expected_sha256 must be 64 lowercase hex characters",
                    ));
                }
                let Some(entry) = manifest.find(&name) else {
                    return Err(message(format!(
                        "destination page is empty; expected sha256 {expected}"
                    )));
                };
                let existing = library
                    .fresh(&entry.hash, &name)
                    .await
                    .context("reading existing native page")?;
                let actual = content_hash(&existing);
                if actual != *expected {
                    return Err(message(format!(
                        "destination page sha256 mismatch: expected {expected}, got {actual}"
                    )));
                }
            } else if let Some(entry) = manifest.find(&name) {
                let bytes = library
                    .fresh(&entry.hash, &name)
                    .await
                    .context("reading existing native page")?;
                empty_native(&bytes)?;
            }
            files.push(FileUpdate { name, data: bytes });
            pages.push(vec![
                row.page.to_string(),
                page_id.clone(),
                row.source.display().to_string(),
            ]);
            Ok(())
        }
        .await;
        if let Err(error) = result {
            failures.push(error.context(format!("page {} ({page_id})", row.page)));
        }
    }
    if !failures.is_empty() {
        return Err(Error::Multiple(failures));
    }
    let entry = manifest
        .find(&format!("{id}.metadata"))
        .ok_or_else(|| message("destination metadata is missing"))?;
    let mut metadata: json::Object =
        serde_json::from_slice(&library.fresh(&entry.hash, &entry.id).await?)
            .context("decoding destination metadata")?;
    metadata.insert(
        "lastModified".into(),
        json::raw(&crate::upload::now_millis().to_string())?,
    );
    files.push(FileUpdate {
        name: entry.id.clone(),
        data: json::compact(&metadata)?,
    });
    let (result, error) = match library
        .client()
        .update_document_files_with_progress(id, &item.hash, &files, &mut |result| {
            progress.set(result.state);
            Ok(())
        })
        .await
    {
        Ok(result) => (result, None),
        Err(failure) => {
            let mut result = failure.progress;
            result.state = settled(result.state, &failure.error);
            let context = format!("import state {}", state(result.state));
            (result, Some(Error::from(failure.error).context(context)))
        }
    };
    progress.set(result.state);
    let print = (|| -> Result<()> {
        output.key_values(out, &[("state", state(result.state).into())])?;
        for name in &result.uploaded {
            output.key_values(out, &[("uploaded", name.clone())])?;
        }
        let rows = pages
            .into_iter()
            .map(|mut p| {
                p.push(state(result.state).into());
                p
            })
            .collect::<Vec<_>>();
        output.table(out, &["PAGE", "PAGE ID", "SOURCE", "STATE"], &rows)?;
        Ok(())
    })();
    finish(result.state, error, print)
}
pub fn read_stroke(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_file(path)?;
    rmscene::parse(&bytes)?;
    Ok(bytes)
}
pub struct PushOptions<'a> {
    pub document: &'a str,
    pub source: &'a Path,
    pub page: usize,
    pub replace: bool,
}
pub async fn push(
    library: &Library,
    options: PushOptions<'_>,
    output: &Output,
    out: &mut dyn Write,
    progress: &crate::runtime::CommitProgress,
) -> Result<()> {
    let bytes = read_stroke(options.source)?;
    push_bytes(library, options, bytes, output, out, progress).await
}
pub async fn push_bytes(
    library: &Library,
    options: PushOptions<'_>,
    bytes: Vec<u8>,
    output: &Output,
    out: &mut dyn Write,
    progress: &crate::runtime::CommitProgress,
) -> Result<()> {
    let item = library
        .resolve(options.document)
        .await
        .context(format!("resolving destination {:?}", options.document))?;
    if !item.is_document() {
        return Err(message(format!(
            "destination {} is not a document",
            item.id
        )));
    }
    let manifest = library
        .item_manifest(&item)
        .await
        .context("fetching destination manifest")?;
    let ids = library
        .content(&item)
        .await
        .context("fetching destination page structure")?
        .import_page_ids()?;
    let page_id = ids
        .get(options.page)
        .ok_or(Error::Page {
            index: options.page,
            pages: ids.len(),
        })?
        .clone();
    let basename = format!("{page_id}.rm");
    let name = format!("{}/{basename}", item.id);
    for entry in &manifest.entries {
        if (entry.id == basename || entry.id.ends_with(&format!("/{basename}"))) && entry.id != name
        {
            return Err(message(format!(
                "incompatible native page association {}",
                entry.id
            )));
        }
    }
    let replaced_sha256 = if let Some(entry) = manifest.find(&name) {
        let existing = library
            .fresh(&entry.hash, &name)
            .await
            .context("reading existing native page")?;
        if options.replace {
            Some(content_hash(&existing))
        } else {
            empty_native(&existing).context(format!("page {} ({page_id})", options.page))?;
            None
        }
    } else {
        None
    };
    let entry = manifest
        .find(&format!("{}.metadata", item.id))
        .ok_or_else(|| message("destination metadata is missing"))?;
    let mut metadata: json::Object =
        serde_json::from_slice(&library.fresh(&entry.hash, &entry.id).await?)
            .context("decoding destination metadata")?;
    metadata.insert(
        "lastModified".into(),
        json::raw(&crate::upload::now_millis().to_string())?,
    );
    let new_sha256 = content_hash(&bytes);
    let files = vec![
        FileUpdate { name, data: bytes },
        FileUpdate {
            name: entry.id.clone(),
            data: json::compact(&metadata)?,
        },
    ];
    let (result, error) = match library
        .client()
        .update_document_files_with_progress(&item.id, &item.hash, &files, &mut |result| {
            progress.set(result.state);
            Ok(())
        })
        .await
    {
        Ok(result) => (result, None),
        Err(failure) => {
            let mut result = failure.progress;
            result.state = settled(result.state, &failure.error);
            let context = format!("push state {}", state(result.state));
            (result, Some(Error::from(failure.error).context(context)))
        }
    };
    progress.set(result.state);
    let print = (|| -> Result<()> {
        let mut pairs = vec![
            ("state", state(result.state).into()),
            ("document_id", item.id.clone()),
            ("page", options.page.to_string()),
            ("page_id", page_id),
            ("source", options.source.display().to_string()),
            ("sha256", new_sha256),
        ];
        if let Some(replaced) = replaced_sha256 {
            pairs.push(("replaced_sha256", replaced));
        }
        output.key_values(out, &pairs)?;
        for name in &result.uploaded {
            output.key_values(out, &[("uploaded", name.clone())])?;
        }
        Ok(())
    })();
    finish(result.state, error, print)
}
pub fn state(state: UpdateState) -> &'static str {
    match state {
        UpdateState::Staged => "staged",
        UpdateState::CommitUnknown => "commit-unknown",
        UpdateState::Committed => "committed",
        UpdateState::Verified => "verified",
    }
}
pub fn finish(state: UpdateState, error: Option<Error>, print: Result<()>) -> Result<()> {
    match (error, print) {
        (None, Ok(())) => Ok(()),
        (Some(e), Ok(())) | (None, Err(e)) => Err(after_commit(state, e)),
        (Some(a), Err(b)) => Err(after_commit(state, Error::Multiple(vec![a, b]))),
    }
}
