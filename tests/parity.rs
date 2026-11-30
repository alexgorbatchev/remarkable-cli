//! Behavior shared with the Go implementation that existing installations rely on.
mod common;
use cli_command_kit::Mode;
use common::{Cloud, DEST, FOLDER, PDF, RM, SOURCE, content};
use remarkable_cli::{
    doc,
    error::{self, Error, commit_rejected, settled},
    json,
    library::{Content, Item, Library, decode, live_items, verify_blob},
    numbers,
    output::Output,
    pdfium, runtime, upload,
};
use remarkable_cloud::{ErrorKind, FileUpdate, ItemMetadata, StatusError, UpdateState};
use serde_json::json;
use std::{
    path::Path,
    process::{Command, Output as Finished},
};

const THIRD: &str = "44444444-4444-4444-8444-444444444444";

fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new()
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
}

/// Runs the CLI with an isolated home, configuration and cache.
fn cli(cloud: &Cloud, dir: &Path, agent: bool, args: &[&str]) -> Finished {
    let config = dir.join("config");
    if !config.exists() {
        cloud.config(&config);
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_remarkable"));
    command
        .env_clear()
        .env("HOME", dir.join("home"))
        .env("REMARKABLE_HOST", &cloud.url)
        .env("REMARKABLE_CONFIG", &config)
        .env("REMARKABLE_CACHE_DIR", dir.join("cache"))
        .env("PDFIUM_BUNDLED_CACHE_DIR", dir.join("pdfium"))
        .env("PDFIUM_NO_AUTO_DOWNLOAD", "1")
        .current_dir(dir)
        .args(args);
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    if agent {
        command.env("AGENT", "1");
    }
    command.output().unwrap()
}
fn stdout(finished: &Finished) -> String {
    String::from_utf8_lossy(&finished.stdout).into_owned()
}
fn stderr(finished: &Finished) -> String {
    String::from_utf8_lossy(&finished.stderr).into_owned()
}

fn metadata_item(cloud: &Cloud, id: &str, metadata: &str) {
    cloud.state.lock().unwrap().put_item(
        id,
        vec![FileUpdate {
            name: format!("{id}.metadata"),
            data: metadata.into(),
        }],
    );
}

#[tokio::test]
async fn cached_and_downloaded_bytes_are_verified_against_their_address() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let cache = dir.path().join("cache");
    let library = cloud.library(Some(cache.clone()));
    let hash = remarkable_cloud::content_hash(RM);
    assert_eq!(library.blob(&hash, "p0.rm").await.unwrap(), RM);
    let cached = cache.join("blobs").join(&hash);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&cache), 0o700);
        assert_eq!(mode(&cache.join("blobs")), 0o700);
        assert_eq!(mode(&cached), 0o600);
    }
    std::fs::write(&cached, b"corrupt").unwrap();
    assert_eq!(library.blob(&hash, "p0.rm").await.unwrap(), RM);
    assert_eq!(std::fs::read(&cached).unwrap(), RM);

    cloud
        .state
        .lock()
        .unwrap()
        .blobs
        .insert(hash.clone(), b"tampered".to_vec());
    assert_eq!(library.blob(&hash, "p0.rm").await.unwrap(), RM);
    let error = library.fresh(&hash, "p0.rm").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid schema format: blob checksum mismatch"
    );
    for hash in ["", "../x", &hash.to_uppercase()] {
        assert!(library.blob(hash, "x").await.is_err());
        assert!(library.fresh(hash, "x").await.is_err());
    }
    std::fs::remove_file(&cached).unwrap();
    std::fs::create_dir(&cached).unwrap();
    let error = library.blob(&hash, "p0.rm").await.unwrap_err();
    assert!(error.to_string().starts_with("read cached blob: "));
}

#[test]
fn version_three_roots_hash_their_children_and_version_four_roots_their_bytes() {
    let entry = remarkable_cloud::SchemaEntry::new(remarkable_cloud::content_hash(RM), "a", 0, 1);
    let document =
        remarkable_cloud::encode_cloud_manifest(std::slice::from_ref(&entry), false).unwrap();
    for name in ["root.docSchema", "a.docSchema"] {
        verify_blob(&document.hash, name, &document.data).unwrap();
    }
    let root = remarkable_cloud::encode_cloud_manifest(&[entry], true).unwrap();
    verify_blob(&root.hash, "root.docSchema", &root.data).unwrap();
    assert!(verify_blob(&root.hash, "a.docSchema", &root.data).is_err());
}

#[tokio::test]
async fn listings_accept_nulls_and_hide_everything_below_trashed_folders() {
    let cloud = Cloud::seeded();
    metadata_item(
        &cloud,
        THIRD,
        r#"{"type":"DocumentType","visibleName":"Nulls","parent":null,"version":null}"#,
    );
    let library = cloud.client();
    let names = |items: &[Item]| -> Vec<String> {
        items
            .iter()
            .map(|item| item.metadata.visible_name.clone())
            .collect()
    };
    let items = doc::list(&library, "", "", "", 0).await.unwrap();
    assert_eq!(
        names(&items),
        ["Folder", "Nulls", "Source", "Destination"],
        "{items:?}"
    );
    let item = |id: &str, parent: &str, deleted: bool| {
        Item::new(remarkable_cloud::Item::new(
            id,
            "",
            ItemMetadata {
                item_type: "CollectionType".into(),
                visible_name: id.into(),
                parent: parent.into(),
                deleted,
                ..Default::default()
            },
            vec![],
        ))
    };
    let live = live_items(vec![
        item("trashed", "trash", false),
        item("inside", "trashed", false),
        item("deeper", "inside", false),
        item("deleted", "", true),
        item("below", "deleted", false),
        item("orphan", "missing", false),
        item("x", "y", false),
        item("y", "x", false),
        item("kept", "", false),
    ]);
    assert_eq!(names(&live), ["orphan", "x", "y", "kept"]);
    let (tree, omitted) = doc::tree(&live);
    assert_eq!(tree.children.len(), 1);
    assert_eq!(omitted, 3);
}

#[test]
fn tree_counts_items_that_cannot_reach_the_root() {
    let cloud = Cloud::seeded();
    metadata_item(
        &cloud,
        THIRD,
        r#"{"type":"DocumentType","visibleName":"Orphan","parent":"missing"}"#,
    );
    let dir = scratch();
    let tree = stdout(&cli(&cloud, dir.path(), true, &["doc", "tree"]));
    assert_eq!(
        tree,
        "* /\n  * Folder/\n    * Destination\n  * Source\nWARN: Items omitted: 1; parent chain contains a missing folder, a non-folder, or a cycle; use 'doc list' to see them\n"
    );
}

#[tokio::test]
async fn queries_resolve_ids_paths_and_names_containing_slashes() {
    let cloud = Cloud::seeded();
    {
        let mut state = cloud.state.lock().unwrap();
        state.document(THIRD, "AC/DC", FOLDER, content(&["x0"]), false);
    }
    let library = cloud.client();
    for (query, id) in [
        (SOURCE, SOURCE),
        (" Source ", SOURCE),
        ("Folder/Destination", DEST),
        ("/Folder/", FOLDER),
        ("AC/DC", THIRD),
    ] {
        assert_eq!(library.resolve(query).await.unwrap().id, id, "{query}");
    }
    for (query, text) in [
        ("", "item not found: empty query"),
        ("/", "item not found: empty path"),
        ("None", "item not found: name None"),
        (
            "Folder/None",
            "item not found: path segment 'None' in 'Folder/None'",
        ),
        (
            "Source/x",
            "item not found: path segment 'Source' in 'Source/x'",
        ),
    ] {
        let error = library.resolve(query).await.unwrap_err();
        assert_eq!(error.to_string(), text);
        assert_eq!(error.exit_status(), 3);
    }
    assert_eq!(
        library
            .resolve_by_id("nobody")
            .await
            .unwrap_err()
            .to_string(),
        "item not found: id nobody"
    );
    metadata_item(
        &cloud,
        THIRD,
        r#"{"type":"DocumentType","visibleName":"Source","parent":"gone"}"#,
    );
    let dir = scratch();
    let ambiguous = cli(&cloud, dir.path(), false, &["doc", "inspect", "Source"]);
    assert_eq!(ambiguous.status.code(), Some(1));
    assert_eq!(
        stderr(&ambiguous),
        format!(
            "[ERROR] resolving document \"Source\": ambiguous item name: \"Source\" matches 2 items\n\
             ┌──────────────────────────────────────┬────────┬───────────┐\n\
             │                  ID                  │ FOLDER │ REACHABLE │\n\
             ├──────────────────────────────────────┼────────┼───────────┤\n\
             │ {SOURCE} │ /      │ yes       │\n\
             │ {THIRD} │ -      │ no        │\n\
             └──────────────────────────────────────┴────────┴───────────┘\n"
        )
    );
}

#[tokio::test]
async fn flattened_roots_group_files_by_item() {
    let cloud = Cloud::new();
    {
        let mut state = cloud.state.lock().unwrap();
        let mut entries = Vec::new();
        for (name, data) in [
            (
                format!("{SOURCE}.metadata"),
                r#"{"visibleName":"Flat","parent":""}"#,
            ),
            (format!("{SOURCE}.content"), r#"{"pages":["p0"]}"#),
            (format!("{DEST}.content"), "{}"),
        ] {
            let hash = remarkable_cloud::content_hash(data.as_bytes());
            state.blobs.insert(hash.clone(), data.into());
            entries.push(remarkable_cloud::SchemaEntry::new(
                hash,
                name,
                0,
                data.len() as i64,
            ));
        }
        let root = remarkable_cloud::encode_cloud_manifest(&entries, true).unwrap();
        state.root.hash = root.hash.clone();
        state.blobs.insert(root.hash, root.data);
    }
    let library = cloud.client();
    let item = library.resolve("Flat").await.unwrap();
    assert_eq!(item.id, SOURCE);
    assert!(item.is_document());
    assert_eq!(library.content(&item).await.unwrap().page_ids(), ["p0"]);
    let unnamed = library.resolve_by_id(DEST).await.unwrap();
    assert_eq!(unnamed.metadata.visible_name, DEST);
    assert!(library.resolve_by_id("nobody").await.is_err());
}

#[test]
fn unopened_documents_have_no_pages() {
    let cloud = Cloud::seeded();
    cloud.state.lock().unwrap().document(
        THIRD,
        "Pending",
        "",
        json!({"fileType":"pdf","pages":null,"cPages":null,"pageCount":2}),
        false,
    );
    let dir = scratch();
    let inspected = cli(
        &cloud,
        dir.path(),
        true,
        &["doc", "inspect", "Pending", "--pages"],
    );
    assert_eq!(stderr(&inspected), "");
    assert!(stdout(&inspected).contains("Format: pdf\nPages: 0\n"));
    let content: Content = decode(b"null").unwrap();
    assert!(content.import_page_ids().is_err());
    for text in [
        r#"{"cPages":{"pages":[{"id":"a","deleted":{"value":1}}]}}"#,
        r#"{"pages":["b"],"cPages":{"pages":[{"id":"a"}]}}"#,
        r#"{"pages":["a","a"]}"#,
        r#"{"pages":["a/b"]}"#,
        r#"{"pages":["a"],"pageCount":2}"#,
    ] {
        let content: Content = decode(text.as_bytes()).unwrap();
        assert!(content.import_page_ids().is_err(), "{text}");
    }
}

#[test]
fn credentials_come_from_the_credentials_file_and_must_not_be_json() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let xdg = dir.path().join("xdg/remarkable-cli");
    cloud.config(&xdg.join("credentials"));
    std::fs::write(xdg.join("config.json"), "{}").unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_remarkable"))
            .args(["--no-cache", "auth", "token"])
            .env_clear()
            .env("AGENT", "1")
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("xdg"))
            .current_dir(dir.path())
            .env("REMARKABLE_HOST", &cloud.url)
            .output()
            .unwrap()
    };
    assert_eq!(stdout(&run()), "fake-user\n");
    std::fs::write(xdg.join("credentials"), "{\"devicetoken\": \"x\"}\n").unwrap();
    let rejected = run();
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        stderr(&rejected),
        "ERR: initializing cloud client: load configured credentials: invalid rmapi config: line 1: expected rmapi key: value text, not JSON\n"
    );
    std::fs::remove_file(xdg.join("credentials")).unwrap();
    let missing = run();
    assert_eq!(missing.status.code(), Some(4));
    assert_eq!(
        stderr(&missing),
        format!(
            "ERR: credentials file not found at {}: run 'remarkable auth pair <code>' with a new code from https://my.remarkable.com/device/desktop/connect\n",
            dir.path().join(".rmapi").display()
        )
    );
}

#[test]
fn flags_accept_the_established_value_syntax() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    for args in [
        ["doc", "list", "--limit", "0x1"].as_slice(),
        &["doc", "list", "--limit=9", "--limit", "1"],
        &["doc", "list", "--limit", "1", "--debug=F", "--no-cache=1"],
        &["--no-cache=TRUE", "doc", "list", "--limit=1"],
    ] {
        let listed = cli(&cloud, dir.path(), true, args);
        assert_eq!(stderr(&listed), "");
        assert_eq!(stdout(&listed).lines().count(), 2, "{args:?}");
    }
    let all = cli(&cloud, dir.path(), true, &["doc", "list", "--limit", "-1"]);
    assert_eq!(stdout(&all).lines().count(), 4);
    let none = cli(&cloud, dir.path(), true, &["doc", "list", "--query", "-x"]);
    assert_eq!(stdout(&none), "ID\tNAME\tTYPE\tMODIFIED\n");
    for args in [
        ["status"].as_slice(),
        &["doc", "status"],
        &["doc", "list", "--debug=maybe"],
        &["doc", "list", "--limit", "1.5"],
    ] {
        let rejected = cli(&cloud, dir.path(), true, args);
        assert_eq!(rejected.status.code(), Some(1), "{args:?}");
        assert!(rejected.stdout.is_empty());
    }
    for args in [
        ["doc", "--debug"].as_slice(),
        &["skill", "reference"],
        &["completion", "--no-cache"],
    ] {
        let help = cli(&cloud, dir.path(), true, args);
        assert_eq!(help.status.code(), Some(0), "{args:?}");
        assert!(stdout(&help).starts_with(remarkable_cli::commands::ALERT));
    }
    let version = cli(&cloud, dir.path(), true, &["-v"]);
    assert_eq!(stdout(&version), concat!(env!("CARGO_PKG_VERSION"), "\n"));
    assert_eq!(numbers::integer("-0x10"), Ok(-16));
    assert_eq!(numbers::dpi("99999999999"), Ok(i32::MAX));
    assert!(numbers::integer("9223372036854775808").is_err());
    assert!(numbers::float("Inf").unwrap().is_infinite());
    assert!(numbers::float("x").is_err());
}

#[test]
fn human_tables_center_headers_and_trim_cells() {
    let mut out = Vec::new();
    let output = Output::new(Mode::Human);
    output
        .table(
            &mut out,
            &["ID", "NAME"],
            &[
                vec!["1".into(), " 中文 padded ".into()],
                vec!["22222".into(), "tab\t".into()],
            ],
        )
        .unwrap();
    output.table(&mut out, &["EMPTY"], &[]).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "┌───────┬─────────────┐\n\
         │  ID   │    NAME     │\n\
         ├───────┼─────────────┤\n\
         │ 1     │ 中文 padded │\n\
         │ 22222 │ tab\\t       │\n\
         └───────┴─────────────┘\n\
         ┌───────┐\n│ EMPTY │\n└───────┘\n"
    );
}

#[test]
fn paths_are_printed_as_given_and_exports_have_public_modes() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let home = dir.path().join("home");
    let path = home.join("out/./pages");
    let synced = cli(
        &cloud,
        dir.path(),
        true,
        &[
            "doc",
            "sync",
            SOURCE,
            "--format=rm",
            "-o",
            path.to_str().unwrap(),
        ],
    );
    let page = home.join("out/pages/Source/page-000.rm");
    assert!(
        stdout(&synced).starts_with(&format!("written: {}\n", page.display())),
        "{}",
        stdout(&synced)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&page).unwrap().permissions().mode() & 0o777;
        assert!([0o644, 0o640, 0o600].contains(&mode), "{mode:o}");
        std::fs::set_permissions(&page, std::fs::Permissions::from_mode(0o600)).unwrap();
        cli(
            &cloud,
            dir.path(),
            true,
            &[
                "doc",
                "sync",
                SOURCE,
                "--format=rm",
                "-f",
                "-o",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(
            std::fs::metadata(&page).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let notebook = json!({"fileType":"notebook","pages":["n0"]});
    cloud.state.lock().unwrap().put_item(
        THIRD,
        vec![
            FileUpdate {
                name: format!("{THIRD}.metadata"),
                data: br#"{"type":"DocumentType","visibleName":"Notebook"}"#.to_vec(),
            },
            FileUpdate {
                name: format!("{THIRD}.content"),
                data: notebook.to_string().into_bytes(),
            },
        ],
    );
    for args in [
        ["doc", "sync", THIRD, "-o", "x"].as_slice(),
        &["doc", "render", THIRD, "-o", "x.png"],
        &["doc", "cat", THIRD, "--format=text"],
        &["doc", "search", THIRD, "x"],
        &["doc", "links", THIRD],
    ] {
        let failed = cli(&cloud, dir.path(), true, args);
        assert_eq!(
            stderr(&failed),
            format!("ERR: document has no background PDF: {THIRD}\n"),
            "{args:?}"
        );
        assert_eq!(failed.status.code(), Some(1));
    }
    assert!(!dir.path().join("x").exists());
}

#[test]
fn archives_keep_their_evidence_layout_and_private_mode() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let path = dir.path().join("home.zip");
    let archived = cli(
        &cloud,
        dir.path(),
        true,
        &["doc", "archive", SOURCE, "-o", path.to_str().unwrap()],
    );
    assert!(stdout(&archived).contains(&format!("output: {}\n", path.display())));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    assert!(zip.by_name("evidence/document.docSchema").is_ok());
    let snapshot = std::io::read_to_string(zip.by_name("evidence/snapshot.json").unwrap()).unwrap();
    let keys: Vec<_> = snapshot
        .lines()
        .filter_map(|line| line.strip_prefix("  \""))
        .filter_map(|line| line.split_once('"').map(|(key, _)| key))
        .collect();
    assert_eq!(
        keys,
        [
            "format_version",
            "document_id",
            "document_hash",
            "root",
            "manifest_sha256",
            "files"
        ]
    );
    assert!(snapshot.ends_with("}\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let again = cli(
        &cloud,
        dir.path(),
        true,
        &["doc", "archive", SOURCE, "-o", path.to_str().unwrap()],
    );
    assert_eq!(
        stderr(&again),
        format!("ERR: archive output already exists: {}\n", path.display())
    );
}

#[tokio::test]
async fn evidence_records_the_author_and_accepts_absent_fields() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    std::fs::write(dir.path().join("in.pdf"), PDF).unwrap();
    let uploaded = cli(
        &cloud,
        dir.path(),
        true,
        &[
            "doc",
            "upload",
            "in.pdf",
            "--title",
            "A <b> & c",
            "--evidence",
            "e.json",
            "--initialize-pages",
        ],
    );
    assert!(stdout(&uploaded).contains("\nevidence: e.json\n"));
    let path = dir.path().join("e.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""title": "A \u003cb\u003e \u0026 c","#));
    let author = text.find("\"author_uuid\"").unwrap();
    assert!(author < text.find("\"page_ids\"").unwrap());
    let id = upload::read_evidence(&path).unwrap().result.id;
    {
        let state = cloud.state.lock().unwrap();
        let files = state.files(&id);
        let metadata = String::from_utf8_lossy(&files[&format!("{id}.metadata")]).into_owned();
        assert!(metadata.contains(r#""visibleName":"A \u003cb\u003e \u0026 c""#));
    }
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["result"]["uploaded"] = serde_json::Value::Null;
    std::fs::write(&path, value.to_string()).unwrap();
    let check = || cli(&cloud, dir.path(), true, &["doc", "upload-check", "e.json"]);
    assert!(stdout(&check()).starts_with("state: verified\n"));
    let other = "55555555-5555-4555-8555-555555555555";
    value["author_uuid"] = other.into();
    std::fs::write(&path, value.to_string()).unwrap();
    assert_eq!(
        stderr(&check()),
        "ERR: upload recovery native author identity differs\n"
    );
    value["author_uuid"] = serde_json::Value::Null;
    std::fs::write(&path, value.to_string()).unwrap();
    assert_eq!(
        stderr(&check()),
        "ERR: upload evidence has missing or invalid author UUID\n"
    );
    let content = |text: &str| upload::check_identity(&Default::default(), text.as_bytes());
    assert!(content("{").is_err());
    assert!(content("{}").is_err());
}

#[test]
fn settings_files_are_compact_and_escape_like_existing_documents() {
    let object = json::object(br#"{ "b" : [ 1.50 , "a \" <x>" ] , "a" : { "k y" : null } }"#);
    assert_eq!(
        String::from_utf8(json::compact(&object.unwrap()).unwrap()).unwrap(),
        r#"{"a":{"k y":null},"b":[1.50,"a \" \u003cx\u003e"]}"#
    );
}

#[test]
fn rejected_commits_stay_staged() {
    let status = |op: &str, status_code| {
        remarkable_cloud::Error::from(StatusError {
            op: op.into(),
            status_code,
            body: String::new(),
            kind: None,
            body_error: None,
        })
    };
    for rejected in [
        status("commit root", 400),
        status("commit root", 499),
        status("renew user token", 500),
        remarkable_cloud::Error::Domain {
            kind: ErrorKind::Unauthorized,
            message: "missing device token".into(),
        },
    ] {
        assert!(commit_rejected(&rejected), "{rejected}");
        assert_eq!(
            settled(UpdateState::CommitUnknown, &rejected),
            UpdateState::Staged
        );
        assert_eq!(
            settled(UpdateState::Committed, &rejected),
            UpdateState::Committed
        );
    }
    let uncertain = status("commit root", 500);
    assert_eq!(
        settled(UpdateState::CommitUnknown, &uncertain),
        UpdateState::CommitUnknown
    );
}

#[test]
fn a_rejected_import_reports_staged_and_exits_by_its_cause() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    std::fs::write(dir.path().join("a.rm"), RM).unwrap();
    let import = |mapping: &str| {
        std::fs::write(dir.path().join("m.json"), mapping).unwrap();
        cli(
            &cloud,
            dir.path(),
            true,
            &["doc", "import", DEST, "--mapping", "m.json"],
        )
    };
    let invalid = import(
        r#"[{"source":"a.rm","page":9},{"source":"b.rm","page":0},{"source":"a.rm","page":0}]"#,
    );
    assert_eq!(invalid.status.code(), Some(3));
    let report = stderr(&invalid);
    let lines: Vec<_> = report.lines().collect();
    assert_eq!(
        lines[0],
        "ERR: page 9 has duplicate or out-of-range mapping"
    );
    assert!(lines[1].starts_with("page 0 source b.rm: open b.rm: "));
    assert_eq!(lines[2], "page 0 has duplicate or out-of-range mapping");
    assert_eq!(cloud.state.lock().unwrap().writes(), 0);
    cloud.state.lock().unwrap().commit_status = 400;
    let rejected = import(r#"[{"source":"a.rm","page":0}]"#);
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        stdout(&rejected),
        format!(
            "state: staged\nuploaded: {DEST}/d0.rm\nuploaded: {DEST}.metadata\nPAGE\tPAGE ID\tSOURCE\tSTATE\n0\td0\ta.rm\tstaged\n"
        )
    );
    assert!(
        stderr(&rejected)
            .starts_with("ERR: import state staged: commit root failed with status 400")
    );
    assert_eq!(cloud.state.lock().unwrap().commits(), 1);
}

#[test]
fn pages_beyond_the_document_exit_missing() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    for (args, text) in [
        (
            ["doc", "links", SOURCE, "--page=99"].as_slice(),
            "page index out of bounds: page index 99",
        ),
        (
            &["doc", "cat", SOURCE, "--format=text", "--page=99"],
            "extracting text: page index out of bounds: page index 99",
        ),
        (
            &["doc", "cat", SOURCE, "--page=99"],
            "page index out of bounds: 99 (document has 2 pages)",
        ),
    ] {
        let failed = cli(&cloud, dir.path(), true, args);
        assert_eq!(failed.status.code(), Some(3));
        assert_eq!(stderr(&failed), format!("ERR: {text}\n"));
    }
}

#[test]
fn server_reasons_are_escaped_and_bounded() {
    let text = |body: String| {
        Error::from(remarkable_cloud::Error::from(StatusError {
            op: "get root state".into(),
            status_code: 403,
            body,
            kind: Some(ErrorKind::Unauthorized),
            body_error: None,
        }))
        .to_string()
    };
    assert_eq!(
        text("say \"no\"\n".into()),
        "unauthorized: missing or invalid credentials: get root state failed with status 403: say \\\"no\\\"\\n"
    );
    let long = text("é".repeat(4000));
    assert!(long.ends_with("é [truncated]"));
    assert!(long.len() < 4300);
    let joined = Error::from(remarkable_cloud::Error::Multiple(vec![
        remarkable_cloud::Error::Message("a".into()),
        remarkable_cloud::Error::RedirectLimit,
    ]));
    assert_eq!(joined.to_string(), "a\nstopped after 10 redirects");
}

#[test]
fn pairing_is_advised_wherever_credentials_failed() {
    let unauthorized = || {
        Error::from(remarkable_cloud::Error::Domain {
            kind: ErrorKind::Unauthorized,
            message: "x".into(),
        })
    };
    let commit = error::after_commit(UpdateState::Committed, unauthorized());
    assert_eq!(commit.exit_status(), 6);
    assert!(commit.needs_pairing());
    assert!(Error::Multiple(vec![Error::Deadline, unauthorized()]).needs_pairing());
    assert!(Error::Credentials("x".into()).context("y").needs_pairing());
    assert!(!Error::Deadline.needs_pairing());
}

#[test]
fn debug_traces_one_numbered_line_per_request() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let traced = cli(
        &cloud,
        dir.path(),
        true,
        &["doc", "cat", SOURCE, "--format=rm", "--debug"],
    );
    assert_eq!(traced.stdout, RM);
    let trace = stderr(&traced);
    let lines: Vec<_> = trace.lines().collect();
    assert!(
        lines[0].starts_with("[API #1] GET /sync/v3/root -> 200 OK ("),
        "{trace}"
    );
    assert!(lines[0].ends_with("ms)"));
    assert!(
        lines
            .last()
            .unwrap()
            .contains(&format!(" ({SOURCE}/p0.rm) -> 200 OK (")),
        "{trace}"
    );
    cloud.state.lock().unwrap().reject_status = 404;
    let failed = cli(&cloud, dir.path(), true, &["doc", "list", "--debug"]);
    assert!(stderr(&failed).contains("-> 404 Not Found ("));
}

#[test]
fn pdf_commands_need_no_download() {
    let cloud = Cloud::seeded();
    let dir = scratch();
    let rendered = cli(
        &cloud,
        dir.path(),
        true,
        &["doc", "render", SOURCE, "--dpi=24", "-o", "a/b.png"],
    );
    assert_eq!(stdout(&rendered), "OK: Rendered page 0 to a/b.png\n");
    assert!(dir.path().join("pdfium/pdfium-8066").is_dir());
    pdfium::prepare().unwrap();
}

#[test]
fn latencies_round_to_milliseconds() {
    use std::time::Duration;
    for (micros, text) in [
        (100, "0s"),
        (12_499, "12ms"),
        (12_500, "13ms"),
        (1_500_000, "1.5s"),
        (2_000_000, "2s"),
        (61_250_000, "1m1.25s"),
    ] {
        assert_eq!(runtime::duration(Duration::from_micros(micros)), text);
    }
}

#[tokio::test]
async fn listing_failures_name_every_item() {
    let cloud = Cloud::seeded();
    {
        let mut state = cloud.state.lock().unwrap();
        for id in [SOURCE, DEST] {
            let files = state.files(id);
            let hash = remarkable_cloud::content_hash(&files[&format!("{id}.metadata")]);
            state.blobs.remove(&hash);
        }
    }
    let library: Library = cloud.client();
    let error = library.list().await.unwrap_err();
    assert_eq!(error.exit_status(), 3);
    let text = error.to_string();
    assert_eq!(text.lines().count(), 2, "{text}");
    for id in [SOURCE, DEST] {
        assert!(text.contains(&format!("get metadata {id}.metadata: item not found")));
    }
}
