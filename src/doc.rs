use crate::{
    error::{Error, Result, ResultExt, create_dirs, message, read_file, write_file},
    library::{Item, Library},
    output::{Output, TreeNode, printable_text, printable_uri},
    validation,
};
use remarkable_cloud::Manifest;
use remarkable_render::{Document, PageLink};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Write,
    path::{Component, Path, PathBuf},
};
pub fn sort_items(items: &mut [Item]) {
    let by_id: HashMap<_, _> = items
        .iter()
        .filter(|i| i.is_collection())
        .map(|i| (i.id.clone(), i.clone()))
        .collect();
    let fold = icu_casemap::CaseMapper::new();
    let key = |i: &Item| {
        (
            fold.fold_string(&i.metadata.visible_name).into_owned(),
            i.metadata.visible_name.clone(),
            i.id.clone(),
        )
    };
    let path = |item: &Item| {
        let mut parent = item.metadata.parent.as_str();
        let mut seen = HashSet::new();
        let mut chain = Vec::new();
        while !parent.is_empty() {
            if !seen.insert(parent) {
                return None;
            }
            let folder = by_id.get(parent)?;
            chain.push(key(folder));
            parent = &folder.metadata.parent;
        }
        chain.reverse();
        Some(chain)
    };
    let paths: HashMap<_, _> = items.iter().map(|i| (i.id.clone(), path(i))).collect();
    items.sort_by(|a, b| match (&paths[&a.id], &paths[&b.id]) {
        (Some(a_path), Some(b_path)) => a_path.cmp(b_path).then_with(|| key(a).cmp(&key(b))),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a
            .metadata
            .parent
            .cmp(&b.metadata.parent)
            .then_with(|| key(a).cmp(&key(b))),
    });
}
pub async fn list(
    library: &Library,
    folder: &str,
    kind: &str,
    query: &str,
    limit: i64,
) -> Result<Vec<Item>> {
    let mut items = library.list().await.context("listing cloud items")?;
    sort_items(&mut items);
    let fold = icu_casemap::CaseMapper::new();
    let query = fold.fold_string(query.trim());
    Ok(items
        .into_iter()
        .filter(|i| {
            (folder.is_empty() || i.metadata.parent == folder)
                && (kind.is_empty() || i.metadata.item_type == kind)
                && (query.is_empty()
                    || fold
                        .fold_string(&i.metadata.visible_name)
                        .contains(query.as_ref()))
        })
        .take(if limit > 0 {
            limit as usize
        } else {
            usize::MAX
        })
        .collect())
}
/// The folder tree, and how many items have a parent chain that misses the root.
pub fn tree(items: &[Item]) -> (TreeNode, usize) {
    fn children(items: &[Item], parent: &str, seen: &mut HashSet<String>) -> Vec<TreeNode> {
        items
            .iter()
            .filter(|i| i.metadata.parent == parent)
            .filter_map(|i| {
                if !seen.insert(i.id.clone()) {
                    return None;
                }
                Some(TreeNode {
                    label: format!(
                        "{}{}",
                        i.metadata.visible_name,
                        if i.is_collection() { "/" } else { "" }
                    ),
                    children: if i.is_collection() {
                        children(items, &i.id, seen)
                    } else {
                        vec![]
                    },
                })
            })
            .collect()
    }
    let mut seen = HashSet::new();
    let root = TreeNode {
        label: "/".into(),
        children: children(items, "", &mut seen),
    };
    (root, items.len() - seen.len())
}
async fn resolve(library: &Library, query: &str) -> Result<Item> {
    library
        .resolve(query)
        .await
        .context(format!("resolving document {query:?}"))
}
async fn manifest(library: &Library, item: &Item) -> Result<Manifest> {
    library
        .item_manifest(item)
        .await
        .context("fetching document manifest")
}
async fn page_ids(library: &Library, item: &Item) -> Result<Vec<String>> {
    Ok(library
        .content(item)
        .await
        .context("fetching content schema")?
        .page_ids())
}
fn native_page(ids: &[String], index: usize) -> Result<&str> {
    ids.get(index).map(String::as_str).ok_or(Error::Page {
        index,
        pages: ids.len(),
    })
}
pub async fn pdf(library: &Library, item: &Item, manifest: &Manifest) -> Result<Vec<u8>> {
    let entry = manifest
        .find(&format!("{}.pdf", item.id))
        .or_else(|| manifest.find_suffix(".pdf"))
        .ok_or_else(|| message(format!("document has no background PDF: {}", item.id)))?;
    library
        .blob(&entry.hash, &entry.id)
        .await
        .context("downloading background PDF")
}
fn open_pdf(bytes: Vec<u8>, context: &str) -> Result<Document> {
    crate::pdfium::prepare()?;
    Document::from_bytes(bytes).context(context)
}
fn pdf_page(document: &Document, page: usize) -> Result<isize> {
    if page < document.num_pages() {
        Ok(page as isize)
    } else {
        Err(Error::PdfPage(page))
    }
}
pub async fn strokes(
    library: &Library,
    item: &Item,
    manifest: &Manifest,
    page_id: &str,
) -> Result<Option<Vec<u8>>> {
    let name = format!("{}/{page_id}.rm", item.id);
    let entry = manifest
        .find(&name)
        .or_else(|| manifest.find_suffix(&format!("{page_id}.rm")));
    match entry {
        None => Ok(None),
        Some(entry) => Ok(Some(
            library
                .blob(&entry.hash, &entry.id)
                .await
                .context("downloading stroke blob")?,
        )),
    }
}
pub async fn inspect(
    library: &Library,
    query: &str,
    pages: bool,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let mut ids = Vec::new();
    let mut format = String::new();
    let mut rows = Vec::new();
    if !item.is_collection() {
        let content = library
            .content(&item)
            .await
            .context("fetching content schema")?;
        ids = content.page_ids();
        format = content.file_type;
        if pages {
            let manifest = manifest(library, &item).await?;
            for (index, id) in ids.iter().enumerate() {
                let presence = manifest.find_suffix(&format!("{id}.rm")).map_or_else(
                    || "empty".into(),
                    |entry| format!("present ({} bytes)", entry.size),
                );
                rows.push(vec![index.to_string(), id.clone(), presence]);
            }
        }
    }
    output.key_values(
        out,
        &[
            ("ID", item.id.clone()),
            ("Name", item.metadata.visible_name.clone()),
            ("Type", item.metadata.item_type.clone()),
            ("Format", format),
            ("Pages", ids.len().to_string()),
            ("Modified", item.metadata.last_modified.clone()),
        ],
    )?;
    if !rows.is_empty() {
        if output.mode == cli_command_kit::Mode::Human {
            writeln!(out)?;
        }
        output.table(out, &["PAGE", "PAGE ID", "STROKES"], &rows)?;
    }
    Ok(())
}
pub async fn cat(
    library: &Library,
    query: &str,
    page: usize,
    format: &str,
    out: &mut dyn Write,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let manifest = manifest(library, &item).await?;
    let bytes = match format {
        "pdf" => pdf(library, &item, &manifest).await?,
        "text" => {
            let document = open_pdf(pdf(library, &item, &manifest).await?, "opening PDF")?;
            pdf_page(&document, page)
                .and_then(|page| Ok(document.text(page)?))
                .context("extracting text")?
                .into_bytes()
        }
        _ => {
            let ids = page_ids(library, &item).await?;
            let id = native_page(&ids, page)?;
            let bytes = strokes(library, &item, &manifest, id)
                .await?
                .ok_or_else(|| message(format!("no stroke data found for page {page} ({id})")))?;
            if format == "rm" {
                bytes
            } else {
                rmscene::render_rm_to_svg(&bytes, &Default::default())
                    .context("converting strokes to SVG")?
                    .into_bytes()
            }
        }
    };
    out.write_all(&bytes)?;
    Ok(())
}
pub async fn render(
    library: &Library,
    query: &str,
    page: usize,
    dpi: i32,
    path: &Path,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let manifest = manifest(library, &item).await?;
    let pdf = pdf(library, &item, &manifest).await?;
    let ids = page_ids(library, &item).await?;
    let id = native_page(&ids, page)?;
    let rm = strokes(library, &item, &manifest, id)
        .await?
        .unwrap_or_default();
    let png = page_png(&pdf, page, &rm, dpi).context("rendering page")?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_dirs(parent, "creating output directory")?;
    }
    write_file(path, &png)
}
fn page_png(pdf: &[u8], page: usize, rm: &[u8], dpi: i32) -> Result<Vec<u8>> {
    crate::pdfium::prepare()?;
    Ok(remarkable_render::render_planner_page(
        pdf,
        page as isize,
        rm,
        dpi,
    )?)
}
/// Resolves `.` and `..` lexically, as joined output paths are displayed.
fn clean(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match clean.components().next_back() {
                Some(Component::Normal(_)) => {
                    clean.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => clean.push(part),
            },
            part => clean.push(part),
        }
    }
    clean
}
pub struct SyncOptions<'a> {
    pub output_dir: &'a Path,
    pub format: &'a str,
    pub dpi: i32,
    pub force: bool,
}
pub async fn sync(
    library: &Library,
    query: &str,
    options: SyncOptions<'_>,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let ids = page_ids(library, &item).await?;
    let manifest = manifest(library, &item).await?;
    let pdf = if options.format == "png" {
        pdf(library, &item, &manifest).await?
    } else {
        Vec::new()
    };
    let name = validation::document_dir(&item.metadata.visible_name, &item.id).map_err(message)?;
    let dir = clean(&options.output_dir.join(name));
    let mut results = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        let path = dir.join(format!("page-{index:03}.{}", options.format));
        if !options.force && path.exists() {
            results.push(("skipped", path));
            continue;
        }
        let rm = strokes(library, &item, &manifest, id)
            .await
            .context(format!("downloading strokes for page {index}"))?
            .unwrap_or_default();
        create_dirs(&dir, "creating document output directory")?;
        let bytes = match options.format {
            "rm" => rm,
            "svg" => rmscene::render_rm_to_svg(&rm, &Default::default())
                .context(format!("converting page {index} to SVG"))?
                .into_bytes(),
            _ => page_png(&pdf, index, &rm, options.dpi)
                .context(format!("rendering page {index}"))?,
        };
        write_file(&path, &bytes).context(format!("writing {}", path.display()))?;
        results.push(("written", path));
    }
    let (mut written, mut skipped) = (0, 0);
    for (state, path) in results {
        if state == "written" {
            written += 1
        } else {
            skipped += 1
        };
        let path = printable_text(path.as_os_str().as_encoded_bytes());
        if output.mode == cli_command_kit::Mode::Agent {
            writeln!(out, "{state}: {path}")?;
        } else {
            output.status(
                out,
                if state == "written" { "ok" } else { "info" },
                &format!(
                    "{} {path}",
                    if state == "written" {
                        "Synced"
                    } else {
                        "Skipped unchanged"
                    }
                ),
            )?;
        }
    }
    if output.mode == cli_command_kit::Mode::Human {
        output.separator(out)?;
        output.status(
            out,
            "ok",
            &format!("Sync complete: {written} written, {skipped} skipped"),
        )?;
    }
    Ok(())
}
pub async fn search(
    library: &Library,
    query: &str,
    text: &str,
    whole: bool,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let manifest = manifest(library, &item).await?;
    let doc = open_pdf(pdf(library, &item, &manifest).await?, "parsing PDF")?;
    let mut rows = Vec::new();
    for page in 0..doc.num_pages() {
        let page_text = doc.text(page as isize).context("searching PDF text")?;
        if let Some(snippet) = crate::search::snippet(&page_text, text, whole) {
            rows.push(vec![page.to_string(), snippet]);
        }
    }
    if output.mode == cli_command_kit::Mode::Agent {
        output.table(out, &[], &rows)?;
    } else if rows.is_empty() {
        output.status(out, "info", &format!("No matches found for {text:?}"))?;
    } else {
        output.table(out, &["PAGE", "SNIPPET"], &rows)?;
    }
    Ok(())
}
pub fn link_fields(link: &PageLink) -> Vec<String> {
    fn coordinate(v: f64) -> String {
        let v = v as f32;
        if v == f32::INFINITY {
            "+Inf".into()
        } else if v == f32::NEG_INFINITY {
            "-Inf".into()
        } else {
            v.to_string()
        }
    }
    vec![
        link.index.to_string(),
        link.target_page
            .map_or_else(|| "-".into(), |p| p.to_string()),
        printable_uri(&link.uri),
        link.text.clone(),
        [
            link.rect.left,
            link.rect.bottom,
            link.rect.right,
            link.rect.top,
        ]
        .map(coordinate)
        .join(","),
    ]
}
pub async fn links(
    library: &Library,
    query: &str,
    page: usize,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    let item = resolve(library, query).await?;
    let manifest = manifest(library, &item).await?;
    let doc = open_pdf(pdf(library, &item, &manifest).await?, "parsing PDF")?;
    let links = doc.links(pdf_page(&doc, page)?)?;
    let rows = links.iter().map(link_fields).collect::<Vec<_>>();
    if output.mode == cli_command_kit::Mode::Agent {
        output.table(out, &[], &rows)?;
    } else if rows.is_empty() {
        output.status(out, "info", &format!("No hyperlinks found on page {page}"))?;
    } else {
        output.table(
            out,
            &["LINK #", "TARGET PAGE", "URI", "TEXT", "RECT"],
            &rows,
        )?;
    }
    Ok(())
}
pub fn stroke_inspect(path: &Path, output: &Output, out: &mut dyn Write) -> Result<()> {
    let bytes = read_file(path)?;
    let scene = rmscene::parse(&bytes).context("parsing stroke file")?;
    let mut tools = BTreeMap::<String, usize>::new();
    let mut colors = BTreeMap::<String, usize>::new();
    let mut points = 0;
    let mut lines = 0;
    for line in scene.line_items().filter_map(|i| i.item.value.as_ref()) {
        lines += 1;
        points += line.points.len();
        *tools.entry(line.tool.to_string()).or_default() += 1;
        *colors.entry(line.color.to_string()).or_default() += 1;
    }
    let mut pairs = vec![
        ("File".to_string(), path.display().to_string()),
        ("File Size".into(), format!("{} bytes", bytes.len())),
        ("Total Blocks".into(), scene.blocks.len().to_string()),
        ("Lines".into(), lines.to_string()),
        ("Points".into(), points.to_string()),
    ];
    pairs.extend(
        tools
            .into_iter()
            .map(|(name, n)| (format!("Tool: {name}"), format!("{n} lines"))),
    );
    pairs.extend(
        colors
            .into_iter()
            .map(|(name, n)| (format!("Color: {name}"), format!("{n} lines"))),
    );
    output.key_values(
        out,
        &pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect::<Vec<_>>(),
    )?;
    Ok(())
}
pub fn stroke_export(
    path: &Path,
    width: f64,
    height: f64,
    destination: &str,
    output: &Output,
    out: &mut dyn Write,
) -> Result<()> {
    let mut options = rmscene::SvgOptions::default();
    if width > 0.0 && height > 0.0 {
        options.width_pt = width;
        options.height_pt = height;
    }
    let svg = rmscene::render_rm_to_svg(&read_file(path)?, &options)?;
    if destination.is_empty() {
        out.write_all(svg.as_bytes())?;
    } else {
        write_file(Path::new(destination), svg.as_bytes())
            .context(format!("writing SVG output to {destination}"))?;
        output.status(out, "ok", &format!("Exported SVG to {destination}"))?;
    }
    Ok(())
}
