mod common;
use cli_command_kit::Mode;
use common::*;
use remarkable_cli::{
    archive, doc, import, json,
    output::Output,
    runtime::{self, CommitProgress},
    settings::{self, PageMap, TransferOptions},
    snapshot, upload,
};
use remarkable_cloud::UpdateState;
use serde_json::{Value, json as value};
use std::{io::Read, path::Path, process::Command};

fn tempdir() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(".tmp");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[cfg(unix)]
#[test]
fn interrupt_reports_the_pending_root_state_before_the_single_error() {
    use std::time::{Duration, Instant};
    let cloud = Cloud::seeded();
    cloud.state.lock().unwrap().root_delay = Duration::from_millis(700);
    let dir = tempdir();
    let config = dir.path().join("config");
    cloud.config(&config);
    let source = dir.path().join("source.rm");
    std::fs::write(&source, RM).unwrap();
    let mapping = dir.path().join("mapping.json");
    std::fs::write(
        &mapping,
        serde_json::to_vec(&value!([{"source":source,"page":0}])).unwrap(),
    )
    .unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_remarkable"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "--no-cache",
            "doc",
            "import",
            DEST,
            "--mapping",
            mapping.to_str().unwrap(),
        ])
        .env("REMARKABLE_HOST", &cloud.url)
        .env("AGENT", "1")
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while cloud.state.lock().unwrap().commits() != 1 {
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "root commit must start"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    // The child has installed Tokio's SIGINT handler before starting dispatch.
    assert_eq!(
        unsafe { libc::kill(i32::try_from(child.id()).unwrap(), libc::SIGINT) },
        0
    );
    let result = child.wait_with_output().unwrap();
    assert_eq!(
        result.status.code(),
        Some(6),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("state: commit-unknown"));
    let error = String::from_utf8_lossy(&result.stderr);
    assert_eq!(error.matches("ERR:").count(), 1, "{error}");
    assert!(error.contains("command cancelled"));
    assert_eq!(cloud.state.lock().unwrap().commits(), 1);
}

fn command(cloud: &Cloud, dir: &Path, args: &[&str], agent: bool) -> std::process::Output {
    let config = dir.join("config.json");
    cloud.config(&config);
    let mut command = Command::new(env!("CARGO_BIN_EXE_remarkable"));
    command
        .args(["--config", config.to_str().unwrap(), "--no-cache"])
        .args(args)
        .env("REMARKABLE_HOST", &cloud.url)
        .env("AGENT", if agent { "1" } else { "0" })
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env(
            "PDFIUM_LIB_PATH",
            pdfium_bundled::ensure_pdfium_library(None).unwrap(),
        )
        .env("PDFIUM_NO_AUTO_DOWNLOAD", "1");
    command.output().unwrap()
}
fn text(output: &std::process::Output) -> String {
    assert!(
        output.status.success(),
        "status {:?}, stdout {}, stderr {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[tokio::test]
async fn browse_cat_search_links_render_and_sync_use_native_data() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let output = Output::new(Mode::Agent);
    let dir = tempdir();
    let items = doc::list(&client, "", "", "", 0).await.unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(
        doc::list(&client, FOLDER, "DocumentType", "destination", 1)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        doc::list(&client, "", "CollectionType", "missing", 0)
            .await
            .unwrap()
            .is_empty()
    );
    let (tree, omitted) = doc::tree(&items);
    assert_eq!(omitted, 0);
    assert_eq!(tree.label, "/");
    assert_eq!(tree.children.len(), 2);
    for query in [SOURCE, FOLDER] {
        let mut bytes = Vec::new();
        doc::inspect(&client, query, true, &output, &mut bytes)
            .await
            .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("Name:"));
        if query == SOURCE {
            assert!(text.contains("present (258 bytes)"));
            assert!(text.contains("empty"));
        }
    }
    for (format, expected) in [("pdf", PDF), ("rm", RM)] {
        let mut bytes = Vec::new();
        doc::cat(&client, SOURCE, 0, format, &mut bytes)
            .await
            .unwrap();
        assert_eq!(bytes, expected);
    }
    for format in ["text", "svg"] {
        let mut bytes = Vec::new();
        doc::cat(&client, SOURCE, 0, format, &mut bytes)
            .await
            .unwrap();
        if format == "text" {
            assert_eq!(
                bytes,
                remarkable_render::Document::from_bytes(PDF)
                    .unwrap()
                    .text(0)
                    .unwrap()
                    .as_bytes()
            );
        } else {
            assert!(!bytes.is_empty());
        }
    }
    assert_eq!(
        doc::cat(&client, SOURCE, 99, "rm", &mut Vec::new())
            .await
            .unwrap_err()
            .exit_status(),
        3
    );
    assert!(
        doc::cat(&client, SOURCE, 1, "rm", &mut Vec::new())
            .await
            .is_err()
    );
    for mode in [Mode::Agent, Mode::Human] {
        let output = Output::new(mode);
        for query in ["Link", "not-in-document"] {
            doc::search(&client, SOURCE, query, false, &output, &mut Vec::new())
                .await
                .unwrap();
        }
        let mut bytes = Vec::new();
        doc::links(&client, SOURCE, 0, &output, &mut bytes)
            .await
            .unwrap();
        assert!(!bytes.is_empty());
    }
    let png = dir.path().join("nested/page.png");
    doc::render(&client, SOURCE, 0, 24, &png).await.unwrap();
    assert!(std::fs::read(png).unwrap().starts_with(b"\x89PNG"));
    assert_eq!(
        doc::render(&client, SOURCE, 99, 72, &dir.path().join("bad.png"))
            .await
            .unwrap_err()
            .exit_status(),
        3
    );
    for (format, mode) in [
        ("rm", Mode::Agent),
        ("svg", Mode::Human),
        ("png", Mode::Agent),
    ] {
        let options = || doc::SyncOptions {
            output_dir: dir.path(),
            format,
            dpi: 24,
            force: false,
        };
        let mut bytes = Vec::new();
        doc::sync(&client, SOURCE, options(), &Output::new(mode), &mut bytes)
            .await
            .unwrap();
        assert!(
            String::from_utf8(bytes)
                .unwrap()
                .contains(if mode == Mode::Agent {
                    "written:"
                } else {
                    "Sync complete"
                })
        );
        let mut bytes = Vec::new();
        doc::sync(&client, SOURCE, options(), &Output::new(mode), &mut bytes)
            .await
            .unwrap();
        assert!(
            String::from_utf8(bytes)
                .unwrap()
                .contains(if mode == Mode::Agent {
                    "skipped:"
                } else {
                    "Skipped unchanged"
                })
        );
        doc::sync(
            &client,
            SOURCE,
            doc::SyncOptions {
                force: true,
                ..options()
            },
            &output,
            &mut Vec::new(),
        )
        .await
        .unwrap();
    }
    assert_eq!(cloud.state.lock().unwrap().writes(), 0);
}

#[tokio::test]
async fn sync_rejects_dot_titles_instead_of_escaping_destination() {
    let cloud = Cloud::new();
    cloud
        .state
        .lock()
        .unwrap()
        .document(SOURCE, "..", "", content(&["p0"]), true);
    let dir = tempdir();
    let error = doc::sync(
        &cloud.client(),
        SOURCE,
        doc::SyncOptions {
            output_dir: dir.path(),
            format: "rm",
            dpi: 72,
            force: false,
        },
        &Output::new(Mode::Agent),
        &mut Vec::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("document \"{SOURCE}\" has an invalid output directory name \"..\"")
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(!dir.path().parent().unwrap().join("page-000.rm").exists());
}

#[tokio::test]
async fn archives_preserve_all_native_files_and_never_overwrite() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    let path = dir.path().join("document.zip");
    let mut bytes = Vec::new();
    archive::archive(
        &cloud.client(),
        SOURCE,
        &path,
        &Output::new(Mode::Agent),
        &mut bytes,
    )
    .await
    .unwrap();
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("state: verified")
    );
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let files = cloud.state.lock().unwrap().files(SOURCE);
    for (name, data) in files {
        let mut bytes = Vec::new();
        zip.by_name(&format!("files/{name}"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, data);
    }
    let mut bytes = Vec::new();
    zip.by_name("evidence/snapshot.json")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["document_id"],
        SOURCE
    );
    let old = std::fs::read(&path).unwrap();
    assert!(
        archive::archive(
            &cloud.client(),
            SOURCE,
            &path,
            &Output::new(Mode::Agent),
            &mut Vec::new()
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(path).unwrap(), old);
    assert!(
        archive::archive(
            &cloud.client(),
            FOLDER,
            &dir.path().join("folder.zip"),
            &Output::new(Mode::Agent),
            &mut Vec::new()
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn import_validates_entire_mapping_before_writes_and_preserves_other_files() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let dir = tempdir();
    let rm = dir.path().join("source.rm");
    std::fs::write(&rm, RM).unwrap();
    let progress = CommitProgress::default();
    let output = Output::new(Mode::Agent);
    let before = cloud.state.lock().unwrap().files(DEST);
    let rows = [import::PageImport {
        source: rm.clone(),
        page: 0,
        expected_sha256: None,
    }];
    let mut bytes = Vec::new();
    import::import(&client, DEST, &rows, &output, &mut bytes, &progress)
        .await
        .unwrap();
    assert_eq!(progress.get(), UpdateState::Verified);
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("state: verified")
    );
    let after = cloud.state.lock().unwrap().files(DEST);
    assert_eq!(after[&format!("{DEST}/d0.rm")], RM);
    for suffix in ["pdf", "content", "pagedata"] {
        assert_eq!(
            before[&format!("{DEST}.{suffix}")],
            after[&format!("{DEST}.{suffix}")]
        );
    }
    let meta = json::object(&after[&format!("{DEST}.metadata")]).unwrap();
    assert_eq!(
        json::value(&meta, "unknown").unwrap().to_string(),
        "9007199254740993"
    );
    assert!(
        import::import(
            &client,
            DEST,
            &rows,
            &output,
            &mut Vec::new(),
            &CommitProgress::default()
        )
        .await
        .is_err()
    );
    let writes = cloud.state.lock().unwrap().writes();
    for rows in [
        vec![
            import::PageImport {
                source: rm.clone(),
                page: 1,
                expected_sha256: None,
            },
            import::PageImport {
                source: rm.clone(),
                page: 999,
                expected_sha256: None,
            },
        ],
        vec![
            import::PageImport {
                source: rm.clone(),
                page: 1,
                expected_sha256: None,
            },
            import::PageImport {
                source: rm.clone(),
                page: 1,
                expected_sha256: None,
            },
        ],
        vec![import::PageImport {
            source: dir.path().join("missing.rm"),
            page: 1,
            expected_sha256: None,
        }],
    ] {
        assert!(
            import::import(
                &client,
                DEST,
                &rows,
                &output,
                &mut Vec::new(),
                &CommitProgress::default()
            )
            .await
            .is_err()
        );
        assert_eq!(cloud.state.lock().unwrap().writes(), writes);
    }
    assert!(
        import::import(
            &client,
            FOLDER,
            &rows,
            &output,
            &mut Vec::new(),
            &CommitProgress::default()
        )
        .await
        .is_err()
    );
    assert!(import::empty_native(RM).is_err());
    import::empty_native(rmscene::HEADER_V6).unwrap();
}

#[tokio::test]
async fn import_supports_compare_and_swap_replacement_with_expected_sha256() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let dir = tempdir();
    let initial = dir.path().join("initial.rm");
    let updated = dir.path().join("updated.rm");
    std::fs::write(&initial, RM).unwrap();
    std::fs::write(&updated, rmscene::HEADER_V6).unwrap();
    let initial_sha = remarkable_cloud::content_hash(RM);
    let wrong_sha = remarkable_cloud::content_hash(rmscene::HEADER_V6);

    // Offline mapping validation accepts valid lowercase 64-hex and rejects malformed hashes.
    let map_path = dir.path().join("map.json");
    std::fs::write(
        &map_path,
        serde_json::to_vec(
            &value!([{"source": "updated.rm", "page": 0, "expected_sha256": initial_sha}]),
        )
        .unwrap(),
    )
    .unwrap();
    let parsed = import::mapping(&map_path).unwrap();
    assert_eq!(
        parsed[0].expected_sha256.as_deref(),
        Some(initial_sha.as_str())
    );
    for bad in ["short", &initial_sha.to_ascii_uppercase(), &"z".repeat(64)] {
        std::fs::write(
            &map_path,
            serde_json::to_vec(
                &value!([{"source": "updated.rm", "page": 0, "expected_sha256": bad}]),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(import::mapping(&map_path).is_err(), "{bad}");
    }

    // Seed page 0 with initial strokes; page 1 stays empty.
    let output = Output::new(Mode::Agent);
    import::import(
        &client,
        DEST,
        &[import::PageImport {
            source: initial.clone(),
            page: 0,
            expected_sha256: None,
        }],
        &output,
        &mut Vec::new(),
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    let before = cloud.state.lock().unwrap().files(DEST);
    let writes = cloud.state.lock().unwrap().writes();

    // Invalid hash, empty-page CAS, and mismatched CAS all fail preflight with zero writes.
    for rows in [
        vec![import::PageImport {
            source: updated.clone(),
            page: 0,
            expected_sha256: Some("not-a-hash".into()),
        }],
        vec![import::PageImport {
            source: updated.clone(),
            page: 1,
            expected_sha256: Some(initial_sha.clone()),
        }],
        vec![import::PageImport {
            source: updated.clone(),
            page: 0,
            expected_sha256: Some(wrong_sha.clone()),
        }],
    ] {
        assert!(
            import::import(
                &client,
                DEST,
                &rows,
                &output,
                &mut Vec::new(),
                &CommitProgress::default()
            )
            .await
            .is_err()
        );
        assert_eq!(cloud.state.lock().unwrap().writes(), writes);
    }

    // Matching CAS replaces page 0 alongside an empty-page import on page 1 in one commit.
    let progress = CommitProgress::default();
    let mut out = Vec::new();
    import::import(
        &client,
        DEST,
        &[
            import::PageImport {
                source: updated.clone(),
                page: 0,
                expected_sha256: Some(initial_sha),
            },
            import::PageImport {
                source: initial.clone(),
                page: 1,
                expected_sha256: None,
            },
        ],
        &output,
        &mut out,
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(progress.get(), UpdateState::Verified);
    assert!(String::from_utf8(out).unwrap().contains("state: verified"));
    let after = cloud.state.lock().unwrap().files(DEST);
    assert_eq!(after[&format!("{DEST}/d0.rm")], rmscene::HEADER_V6);
    assert_eq!(after[&format!("{DEST}/d1.rm")], RM);
    for suffix in ["pdf", "content", "pagedata"] {
        assert_eq!(
            before[&format!("{DEST}.{suffix}")],
            after[&format!("{DEST}.{suffix}")]
        );
    }
}

#[tokio::test]
async fn settings_transfer_verifies_source_and_destination_and_avoids_noop_commit() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let map = [
        PageMap {
            source_page: 0,
            destination_page: 0,
        },
        PageMap {
            source_page: 1,
            destination_page: 1,
        },
    ];
    for (source, destination) in [(SOURCE, SOURCE), ("invalid", DEST), (SOURCE, "invalid")] {
        assert!(
            settings::transfer(
                &client,
                TransferOptions {
                    source,
                    destination,
                    mapping: &map,
                    replace_viewport: false
                },
                &Output::new(Mode::Agent),
                &mut Vec::new(),
                &CommitProgress::default()
            )
            .await
            .is_err()
        );
        assert_eq!(cloud.state.lock().unwrap().requests.len(), 0);
    }
    let opts = || TransferOptions {
        source: SOURCE,
        destination: DEST,
        mapping: &map,
        replace_viewport: false,
    };
    let progress = CommitProgress::default();
    let before = cloud.state.lock().unwrap().files(SOURCE);
    settings::transfer(
        &client,
        opts(),
        &Output::new(Mode::Agent),
        &mut Vec::new(),
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(progress.get(), UpdateState::Verified);
    assert_eq!(cloud.state.lock().unwrap().commits(), 0);
    {
        let mut state = cloud.state.lock().unwrap();
        let mut incoming = content(&["p0", "p1"]);
        incoming["tags"] = value!([{"name":"new","timestamp":9007199254740993u64}]);
        incoming["pageTags"] = value!([{"name":"marked","timestamp":1,"pageId":"p1"}]);
        state.document(SOURCE, "Source", "", incoming, true);
    }
    let mut bytes = Vec::new();
    settings::transfer(
        &client,
        opts(),
        &Output::new(Mode::Agent),
        &mut bytes,
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(cloud.state.lock().unwrap().commits(), 1);
    let state = cloud.state.lock().unwrap();
    assert_eq!(
        state.files(SOURCE)[&format!("{SOURCE}.pdf")],
        before[&format!("{SOURCE}.pdf")]
    );
    let dst = json::object(&state.files(DEST)[&format!("{DEST}.content")]).unwrap();
    assert_eq!(json::value(&dst, "pageTags").unwrap()[0]["pageId"], "d1");
    assert_eq!(
        json::value(&dst, "unknown").unwrap()["large"].to_string(),
        "9007199254740993"
    );
}

#[tokio::test]
async fn write_failures_retain_unknown_and_committed_progress() {
    for (status, corrupt, expected) in [
        (400, false, UpdateState::Staged),
        (404, false, UpdateState::Staged),
        (409, false, UpdateState::Staged),
        (500, false, UpdateState::CommitUnknown),
        (200, true, UpdateState::Committed),
    ] {
        let cloud = Cloud::seeded();
        {
            let mut state = cloud.state.lock().unwrap();
            state.commit_status = status;
            state.corrupt_after_commit = corrupt;
        }
        let dir = tempdir();
        let rm = dir.path().join("source.rm");
        std::fs::write(&rm, RM).unwrap();
        let progress = CommitProgress::default();
        let error = import::import(
            &cloud.client(),
            DEST,
            &[import::PageImport {
                source: rm,
                page: 0,
                expected_sha256: None,
            }],
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &progress,
        )
        .await
        .unwrap_err();
        assert_eq!(progress.get(), expected);
        assert_eq!(
            error.exit_status(),
            if expected == UpdateState::Staged {
                1
            } else {
                6
            }
        );
        assert_eq!(cloud.state.lock().unwrap().commits(), 1);
    }
}

#[tokio::test]
async fn upload_records_recoverable_evidence_and_preserves_native_page_identity() {
    for initialized in [false, true] {
        let cloud = Cloud::seeded();
        let dir = tempdir();
        let pdf = dir.path().join("input.pdf");
        std::fs::write(&pdf, PDF).unwrap();
        let evidence = dir.path().join("creation.json");
        let progress = CommitProgress::default();
        let mut bytes = Vec::new();
        upload::upload(
            &cloud.client(),
            &pdf,
            upload::Options {
                title: "Uploaded",
                folder: FOLDER,
                evidence: &evidence,
                initialize_pages: initialized,
            },
            &Output::new(Mode::Agent),
            &mut bytes,
            &progress,
        )
        .await
        .unwrap();
        assert_eq!(progress.get(), UpdateState::Verified);
        let mut e = upload::read_evidence(&evidence).unwrap();
        assert_eq!(e.result.state, UpdateState::Verified);
        assert_eq!(
            e.native_pages,
            if initialized {
                upload::INITIALIZED
            } else {
                upload::PENDING
            }
        );
        assert!(String::from_utf8(bytes).unwrap().contains("commit-unknown"));
        let files = cloud.state.lock().unwrap().files(&e.result.id);
        assert_eq!(files[&format!("{}.pdf", e.result.id)], PDF);
        if initialized {
            upload::check_identity(&e, &files[&format!("{}.content", e.result.id)]).unwrap();
        }
        upload::check(&cloud.client(), &mut e).await.unwrap();
        assert_eq!(cloud.state.lock().unwrap().commits(), 1);
        assert!(upload::write_evidence(&evidence, &e, true).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&evidence).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let mut invalid = e.clone();
        invalid.files[0].sha256 = "bad".into();
        assert!(upload::validate_evidence(&invalid).is_err());
        invalid = e.clone();
        invalid.files[0] = invalid.files[1].clone();
        assert!(upload::validate_evidence(&invalid).is_err());
        invalid = e.clone();
        invalid.native_pages = "unknown".into();
        assert!(upload::validate_evidence(&invalid).is_err());
        invalid = e.clone();
        invalid.version = 999;
        assert!(upload::validate_evidence(&invalid).is_err());
        if initialized {
            invalid = e.clone();
            invalid.page_ids[0] = invalid.result.id.clone();
            assert!(upload::validate_evidence(&invalid).is_err());
            invalid = e.clone();
            invalid.author_uuid = invalid.page_ids[0].clone();
            assert!(upload::validate_evidence(&invalid).is_err());
            invalid = e.clone();
            invalid.author_uuid.clear();
            assert!(upload::validate_evidence(&invalid).is_err());
            invalid = e.clone();
            invalid.author_uuid = FOLDER.into();
            let content = &files[&format!("{}.content", e.result.id)];
            assert!(upload::check_identity(&invalid, content).is_err());
            invalid = e.clone();
            invalid.page_ids.pop();
            assert!(upload::validate_evidence(&invalid).is_err());
        }
    }
}

#[tokio::test]
async fn upload_preflight_rejects_collisions_missing_and_invalid_folders() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    assert!(upload::preflight(&client, "Source", "").await.is_err());
    assert_eq!(
        upload::preflight(&client, "New", "missing")
            .await
            .unwrap_err()
            .exit_status(),
        3
    );
    assert!(upload::preflight(&client, "New", SOURCE).await.is_err());
    cloud
        .state
        .lock()
        .unwrap()
        .collection(FOLDER, "Folder", FOLDER);
    assert!(upload::preflight(&client, "New", FOLDER).await.is_err());
    cloud
        .state
        .lock()
        .unwrap()
        .collection(FOLDER, "Folder", "trash");
    assert!(upload::preflight(&client, "New", FOLDER).await.is_err());
}

#[tokio::test]
async fn fresh_snapshots_reject_corruption_and_changed_associations() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let (root, manifest) = snapshot::root(&client).await.unwrap();
    let before = snapshot::read(&client, &manifest, SOURCE).await.unwrap();
    snapshot::verify(&client, &manifest, &before, None)
        .await
        .unwrap();
    assert_eq!(
        snapshot::read(&client, &manifest, "missing")
            .await
            .unwrap_err()
            .exit_status(),
        3
    );
    cloud
        .state
        .lock()
        .unwrap()
        .document(SOURCE, "Changed", "", content(&["p0"]), true);
    let (_, manifest) = snapshot::root(&client).await.unwrap();
    assert!(
        snapshot::verify(&client, &manifest, &before, None)
            .await
            .is_err()
    );
    assert!(
        snapshot::verify(&client, &manifest, &before, Some(b"{}"))
            .await
            .is_err()
    );
    assert!(snapshot::guard(&client, &root).await.is_err());
    let hash = cloud.state.lock().unwrap().root.hash.clone();
    cloud
        .state
        .lock()
        .unwrap()
        .blobs
        .insert(hash, b"corrupt".to_vec());
    assert!(snapshot::root(&client).await.is_err());
}

#[test]
fn subprocess_cli_executes_all_read_subjects_and_completion_shells() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    for args in [
        vec!["doc", "list"],
        vec!["doc", "tree"],
        vec!["doc", "inspect", SOURCE, "--pages"],
        vec!["doc", "search", SOURCE, "Link"],
        vec!["doc", "links", SOURCE],
        vec!["auth", "status"],
        vec!["auth", "token"],
    ] {
        for agent in [false, true] {
            assert!(
                !text(&command(&cloud, dir.path(), &args, agent)).is_empty() || args[1] == "search"
            );
        }
    }
    for shell in ["bash", "fish", "zsh", "powershell"] {
        for descriptions in [false, true] {
            let mut args = vec!["completion", shell];
            if descriptions {
                args.push("--no-descriptions");
            }
            assert!(text(&command(&cloud, dir.path(), &args, true)).contains("remarkable"));
        }
    }
    let pdf = command(
        &cloud,
        dir.path(),
        &["doc", "cat", SOURCE, "--format=pdf"],
        true,
    );
    assert!(pdf.status.success());
    assert_eq!(pdf.stdout, PDF);
    let png = dir.path().join("page.png");
    text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "render",
            SOURCE,
            "--dpi=24",
            "--output",
            png.to_str().unwrap(),
        ],
        true,
    ));
    assert!(std::fs::read(png).unwrap().starts_with(b"\x89PNG"));
    text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "sync",
            SOURCE,
            "--format=rm",
            "--output-dir",
            dir.path().to_str().unwrap(),
        ],
        true,
    ));
    let archive = dir.path().join("doc.zip");
    text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "archive",
            SOURCE,
            "--output",
            archive.to_str().unwrap(),
        ],
        true,
    ));
}

#[test]
fn subprocess_stroke_and_embedded_skill_contracts_are_complete() {
    let cloud = Cloud::new();
    let dir = tempdir();
    let rm = dir.path().join("source.rm");
    std::fs::write(&rm, RM).unwrap();
    let rm = rm.to_str().unwrap();
    for agent in [false, true] {
        assert!(
            text(&command(
                &cloud,
                dir.path(),
                &["stroke", "inspect", rm],
                agent
            ))
            .contains("Lines:")
        );
        assert!(
            text(&command(
                &cloud,
                dir.path(),
                &["stroke", "export", rm, "--width=100", "--height=200"],
                agent
            ))
            .contains("<svg")
        );
        let svg = dir.path().join(format!("out-{agent}.svg"));
        text(&command(
            &cloud,
            dir.path(),
            &["stroke", "export", rm, "--output", svg.to_str().unwrap()],
            agent,
        ));
        assert!(std::fs::read_to_string(svg).unwrap().contains("<svg"));
    }
    assert_eq!(
        text(&command(&cloud, dir.path(), &["skill"], true)),
        remarkable_cli::skill::SKILL
    );
    let topics = remarkable_cli::skill::topics();
    assert!(
        text(&command(
            &cloud,
            dir.path(),
            &["skill", "reference", "list"],
            true
        ))
        .contains(topics[0])
    );
    for topic in topics {
        let expected = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("skills/remarkable/references")
                .join(format!("{topic}.md")),
        )
        .unwrap();
        assert_eq!(
            text(&command(
                &cloud,
                dir.path(),
                &["skill", "reference", "cat", topic],
                true
            )),
            expected
        );
    }
    assert_eq!(
        text(&command(&cloud, dir.path(), &["--version"], true)),
        concat!(env!("CARGO_PKG_VERSION"), "\n")
    );
    assert!(
        text(&command(&cloud, dir.path(), &[], true)).starts_with(remarkable_cli::commands::ALERT)
    );
}

#[test]
fn subprocess_parse_errors_show_usage_but_runtime_errors_print_once_without_usage() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    for args in [
        vec!["doc", "cat", SOURCE, "--page=-1"],
        vec!["doc", "settings", "transfer", SOURCE, SOURCE, "--mapping=x"],
        vec!["auth", "pair", "bad"],
        vec!["doc", "render", SOURCE, "--dpi=invalid", "--output=x"],
        vec!["doc", "inspect", SOURCE, "--pages=invalid"],
        vec!["skill", "reference", "cat", "missing"],
    ] {
        let result = command(&cloud, dir.path(), &args, true);
        assert_eq!(result.status.code(), Some(1));
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("Usage:"), "{error}");
        assert_eq!(error.matches("ERR:").count(), 1, "{error}");
        assert!(
            error.find("Usage:").unwrap() < error.find("ERR:").unwrap(),
            "{error}"
        );
        assert_eq!(cloud.state.lock().unwrap().requests.len(), 0);
    }
    let result = command(
        &cloud,
        dir.path(),
        &["stroke", "inspect", "missing.rm"],
        true,
    );
    assert_eq!(result.status.code(), Some(3));
    let error = String::from_utf8_lossy(&result.stderr);
    assert_eq!(error.matches("ERR:").count(), 1);
    assert!(!error.contains("Usage:"));
    for (status, exit) in [(401, 4), (404, 1), (500, 5)] {
        cloud.state.lock().unwrap().reject_status = status;
        let result = command(&cloud, dir.path(), &["auth", "status"], true);
        assert_eq!(
            result.status.code(),
            Some(exit),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[tokio::test]
async fn execute_library_reports_parse_help_and_credentials_without_network() {
    for args in [
        vec!["remarkable", "--help"],
        vec!["remarkable", "doc", "cat", "--help"],
        vec!["remarkable", "help", "doc", "cat"],
        vec!["remarkable", "doc"],
        vec!["remarkable", "auth"],
        vec!["remarkable", "doc", "settings"],
    ] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            runtime::execute(args, Mode::Agent, &mut out, &mut err).await,
            0
        );
        assert!(
            String::from_utf8(out)
                .unwrap()
                .starts_with(remarkable_cli::commands::ALERT)
        );
        assert!(err.is_empty());
    }
    let dir = tempdir();
    let config = dir.path().join("missing.json");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        runtime::execute(
            [
                "remarkable",
                "--config",
                config.to_str().unwrap(),
                "auth",
                "status"
            ],
            Mode::Agent,
            &mut out,
            &mut err
        )
        .await,
        4
    );
    assert!(String::from_utf8(err).unwrap().contains("auth pair"));
}

#[tokio::test]
async fn deadline_and_cancellation_keep_pending_root_commit_uncertain() {
    use std::time::Duration;
    for cancel in [false, true] {
        let cloud = Cloud::seeded();
        cloud.state.lock().unwrap().root_delay = Duration::from_millis(700);
        let dir = tempdir();
        let source = dir.path().join("source.rm");
        std::fs::write(&source, RM).unwrap();
        let rows = [import::PageImport {
            source,
            page: 0,
            expected_sha256: None,
        }];
        let client = cloud.client();
        let progress = CommitProgress::default();
        let output = Output::new(Mode::Agent);
        let mut bytes = Vec::new();
        let interrupt = async {
            if cancel {
                tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        if cloud.state.lock().unwrap().commits() == 1 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(2)).await;
                    }
                })
                .await
                .expect("root PUT must start");
                Ok(())
            } else {
                std::future::pending::<std::io::Result<()>>().await
            }
        };
        let error = runtime::with_deadline(
            import::import(&client, DEST, &rows, &output, &mut bytes, &progress),
            &progress,
            Duration::from_millis(300),
            interrupt,
        )
        .await
        .unwrap_err();
        assert_eq!(progress.get(), UpdateState::CommitUnknown);
        assert_eq!(error.exit_status(), 6, "{error}");
        assert_eq!(cloud.state.lock().unwrap().commits(), 1);
    }
    let progress = CommitProgress::default();
    let pending = || std::future::pending::<remarkable_cli::error::Result<()>>();
    assert_eq!(
        runtime::with_deadline(pending(), &progress, Duration::ZERO, std::future::pending())
            .await
            .unwrap_err()
            .exit_status(),
        5
    );
    assert_eq!(
        runtime::with_deadline(pending(), &progress, Duration::from_secs(1), async {
            Ok(())
        })
        .await
        .unwrap_err()
        .exit_status(),
        1
    );
    assert_eq!(
        runtime::with_deadline(pending(), &progress, Duration::from_secs(1), async {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        })
        .await
        .unwrap_err()
        .exit_status(),
        1
    );
}

#[test]
fn subprocess_native_write_commands_create_recovery_evidence_and_transfer_settings() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    text(&command(
        &cloud,
        dir.path(),
        &["auth", "pair", "12345678"],
        true,
    ));
    let config = remarkable_cloud::Config::read_file(&dir.path().join("config.json")).unwrap();
    assert_eq!(config.device_token, "fake-device");
    let pdf = dir.path().join("input.pdf");
    let evidence = dir.path().join("created.json");
    std::fs::write(&pdf, PDF).unwrap();
    text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "upload",
            pdf.to_str().unwrap(),
            "--title=Uploaded",
            "--initialize-pages",
            "--evidence",
            evidence.to_str().unwrap(),
        ],
        true,
    ));
    let uploaded = upload::read_evidence(&evidence).unwrap();
    assert_eq!(uploaded.result.state, UpdateState::Verified);
    assert!(
        text(&command(
            &cloud,
            dir.path(),
            &["doc", "upload-check", evidence.to_str().unwrap()],
            true
        ))
        .contains("state: verified")
    );
    let rm = dir.path().join("input.rm");
    std::fs::write(&rm, RM).unwrap();
    let mapping = dir.path().join("mapping.json");
    std::fs::write(
        &mapping,
        serde_json::to_vec(&value!([{"source":rm,"page":0}])).unwrap(),
    )
    .unwrap();
    assert!(
        text(&command(
            &cloud,
            dir.path(),
            &[
                "doc",
                "import",
                DEST,
                "--mapping",
                mapping.to_str().unwrap()
            ],
            true
        ))
        .contains("state: verified")
    );
    let mut incoming = content(&["p0", "p1"]);
    incoming["tags"] = value!([{"name":"transfer","timestamp":1}]);
    cloud
        .state
        .lock()
        .unwrap()
        .document(SOURCE, "Source", "", incoming, true);
    std::fs::write(&mapping, br#"[{"source_page":0,"destination_page":0}]"#).unwrap();
    assert!(
        text(&command(
            &cloud,
            dir.path(),
            &[
                "doc",
                "settings",
                "transfer",
                SOURCE,
                DEST,
                "--mapping",
                mapping.to_str().unwrap()
            ],
            false
        ))
        .contains("verified")
    );
    let files = cloud.state.lock().unwrap().files(DEST);
    let content: Value = serde_json::from_slice(&files[&format!("{DEST}.content")]).unwrap();
    assert_eq!(content["tags"][0]["name"], "transfer");
    cloud.state.lock().unwrap().commit_status = 500;
    let failed = dir.path().join("uncertain.json");
    let result = command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "upload",
            pdf.to_str().unwrap(),
            "--title=Uncertain",
            "--evidence",
            failed.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(result.status.code(), Some(6));
    assert_eq!(
        upload::read_evidence(&failed).unwrap().result.state,
        UpdateState::CommitUnknown
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stderr)
            .matches("ERR:")
            .count(),
        1
    );
}

fn run(cloud: &Cloud, home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_remarkable"));
    command
        .env("HOME", home)
        .env("AGENT", "1")
        .env("REMARKABLE_HOST", &cloud.url)
        .env_remove("REMARKABLE_CONFIG")
        .env_remove("REMARKABLE_CACHE_DIR")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME");
    command
}
fn credentials(path: &Path, user: &str) {
    remarkable_cloud::Config {
        device_token: "fake-device".into(),
        user_token: user.into(),
    }
    .write_file(path)
    .unwrap();
}
fn connected(cloud: &Cloud, mut command: Command, user: &str) {
    let result = command.args(["auth", "status"]).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let state = cloud.state.lock().unwrap();
    let root = state
        .requests
        .iter()
        .rev()
        .find(|r| r.path == "/sync/v3/root")
        .unwrap();
    assert_eq!(root.headers["authorization"], format!("Bearer {user}"));
}

#[test]
fn isolated_processes_resolve_config_and_cache_precedence_without_global_environment_races() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    let home = dir.path();
    credentials(&home.join(".rmapi"), "fallback-user");
    connected(&cloud, run(&cloud, home), "fallback-user");
    assert!(home.join(".cache/remarkable-cli/blobs").exists());
    let xdg = home.join("config-base");
    credentials(&xdg.join("remarkable-cli/credentials"), "xdg-user");
    let cache = home.join("cache-base");
    let mut command = run(&cloud, home);
    command
        .env("XDG_CONFIG_HOME", &xdg)
        .env("XDG_CACHE_HOME", &cache);
    connected(&cloud, command, "xdg-user");
    assert!(cache.join("remarkable-cli/blobs").exists());
    let env_config = home.join("env.json");
    credentials(&env_config, "environment-user");
    let env_cache = home.join("environment-cache");
    let mut command = run(&cloud, home);
    command
        .env("XDG_CONFIG_HOME", &xdg)
        .env("REMARKABLE_CONFIG", &env_config)
        .env("REMARKABLE_CACHE_DIR", &env_cache);
    connected(&cloud, command, "environment-user");
    assert!(env_cache.join("blobs").exists());
    let explicit = home.join("explicit.json");
    credentials(&explicit, "explicit-user");
    let explicit_cache = home.join("explicit-cache");
    let mut command = run(&cloud, home);
    command
        .env("REMARKABLE_CONFIG", &env_config)
        .env("REMARKABLE_CACHE_DIR", &env_cache)
        .args([
            "--config",
            explicit.to_str().unwrap(),
            "--cache-dir",
            explicit_cache.to_str().unwrap(),
        ]);
    connected(&cloud, command, "explicit-user");
    assert!(explicit_cache.join("blobs").exists());
    let default_xdg = home.join(".config/remarkable-cli/credentials");
    credentials(&default_xdg, "default-xdg-user");
    let mut command = run(&cloud, home);
    command
        .arg("--no-cache")
        .env("REMARKABLE_CACHE_DIR", home.join("disabled-cache"));
    connected(&cloud, command, "default-xdg-user");
    assert!(!home.join("disabled-cache").exists());
}

#[test]
fn pairing_creates_fallback_credentials_and_config_failures_print_once() {
    let cloud = Cloud::new();
    let dir = tempdir();
    let result = run(&cloud, dir.path())
        .args(["auth", "pair", "12345678"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        remarkable_cloud::Config::read_file(&dir.path().join(".rmapi"))
            .unwrap()
            .device_token,
        "fake-device"
    );
    for (name, data, status) in [
        ("invalid.json", b"not credentials".as_slice(), 1),
        ("empty.json", b"", 4),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        let result = run(&cloud, dir.path())
            .args(["--config", path.to_str().unwrap(), "auth", "status"])
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stderr)
                .matches("ERR:")
                .count(),
            1
        );
    }
    let result = run(&cloud, dir.path())
        .args(["--config", dir.path().to_str().unwrap(), "auth", "status"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let result = run(&cloud, dir.path())
        .env("REMARKABLE_HOST", ":bad address")
        .args(["auth", "status"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
}

#[tokio::test]
async fn notebook_create_and_recovery_cover_portrait_landscape_multipage_and_conflicts() {
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let dir = tempdir();

    // 1. Portrait 1-page default Blank notebook in root.
    let portrait_ev = dir.path().join("portrait.json");
    let progress = CommitProgress::default();
    let mut out = Vec::new();
    upload::create(
        &client,
        upload::CreateOptions {
            title: "Portrait Notes",
            folder: "",
            pages: 1,
            orientation: "portrait",
            template: "Blank",
            evidence: &portrait_ev,
        },
        &Output::new(Mode::Agent),
        &mut out,
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(progress.get(), UpdateState::Verified);
    let out_text = String::from_utf8(out).unwrap();
    assert!(out_text.contains("file_type: notebook"));
    assert!(out_text.contains("orientation: portrait"));
    assert!(out_text.contains("template: Blank"));
    assert!(out_text.contains("state: verified"));
    let mut e = upload::read_evidence(&portrait_ev).unwrap();
    assert_eq!(e.file_type, upload::FILE_TYPE_NOTEBOOK);
    assert_eq!(e.orientation, "portrait");
    assert_eq!(e.template, "Blank");
    assert_eq!(e.pages, 1);
    assert_eq!(e.page_ids.len(), 1);
    assert_eq!(e.files.len(), 3);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&portrait_ev)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let files = cloud.state.lock().unwrap().files(&e.result.id);
    assert_eq!(files.len(), 3);
    assert!(!files.contains_key(&format!("{}.pdf", e.result.id)));
    assert_eq!(files[&format!("{}.pagedata", e.result.id)], b"Blank\n");
    let content_json: Value =
        serde_json::from_slice(&files[&format!("{}.content", e.result.id)]).unwrap();
    assert_eq!(content_json["fileType"], "notebook");
    assert_eq!(content_json["formatVersion"], 2);
    assert_eq!(content_json["orientation"], "portrait");
    assert_eq!(content_json["cPages"]["original"]["value"], -1);
    assert!(content_json["cPages"]["pages"][0].get("redir").is_none());
    upload::check(&client, &mut e).await.unwrap();
    assert_eq!(e.result.state, UpdateState::Verified);

    // 2. Landscape 3-page custom template notebook in FOLDER.
    let landscape_ev = dir.path().join("landscape.json");
    upload::create(
        &client,
        upload::CreateOptions {
            title: "Landscape Sketch",
            folder: FOLDER,
            pages: 3,
            orientation: "landscape",
            template: "Grid small",
            evidence: &landscape_ev,
        },
        &Output::new(Mode::Human),
        &mut Vec::new(),
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    let mut le = upload::read_evidence(&landscape_ev).unwrap();
    assert_eq!(le.pages, 3);
    assert_eq!(le.page_ids.len(), 3);
    assert_eq!(le.folder, FOLDER);
    assert_eq!(le.orientation, "landscape");
    assert_eq!(le.template, "Grid small");
    let lfiles = cloud.state.lock().unwrap().files(&le.result.id);
    assert_eq!(
        lfiles[&format!("{}.pagedata", le.result.id)],
        b"Grid small\nGrid small\nGrid small\n"
    );
    let lcontent: Value =
        serde_json::from_slice(&lfiles[&format!("{}.content", le.result.id)]).unwrap();
    let expected_order = upload::page_order(3).unwrap();
    for (i, row) in lcontent["cPages"]["pages"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(row["id"], le.page_ids[i]);
        assert_eq!(row["idx"]["value"], expected_order[i]);
        assert_eq!(row["template"]["value"], "Grid small");
        assert!(row.get("redir").is_none());
    }
    upload::check(&client, &mut le).await.unwrap();

    // 3. Evidence validation and check_identity reject tampered notebook/PDF fields.
    let mut bad = le.clone();
    bad.file_type = "epub".into();
    assert!(upload::validate_evidence(&bad).is_err());
    bad = le.clone();
    bad.native_pages = upload::PENDING.into();
    assert!(upload::validate_evidence(&bad).is_err());
    bad = le.clone();
    bad.orientation = "diagonal".into();
    assert!(upload::validate_evidence(&bad).is_err());
    bad = le.clone();
    bad.template.clear();
    assert!(upload::validate_evidence(&bad).is_err());
    bad = le.clone();
    bad.files.push(upload::UploadFile {
        name: format!("{}.pdf", le.result.id),
        sha256: remarkable_cloud::content_hash(PDF),
        size: PDF.len() as i64,
    });
    assert!(upload::validate_evidence(&bad).is_err());
    let mut bad_pdf = e.clone();
    bad_pdf.file_type.clear();
    assert!(upload::validate_evidence(&bad_pdf).is_err());

    let mut wrong_type = lcontent.clone();
    wrong_type["fileType"] = value!("pdf");
    assert!(upload::check_identity(&le, &serde_json::to_vec(&wrong_type).unwrap()).is_err());
    let mut wrong_orient = lcontent.clone();
    wrong_orient["orientation"] = value!("portrait");
    assert!(upload::check_identity(&le, &serde_json::to_vec(&wrong_orient).unwrap()).is_err());
    let mut with_redir = lcontent.clone();
    with_redir["cPages"]["pages"][0]["redir"] = value!({"timestamp": "1:2", "value": 0});
    assert!(upload::check_identity(&le, &serde_json::to_vec(&with_redir).unwrap()).is_err());
    let mut wrong_tpl = lcontent.clone();
    wrong_tpl["cPages"]["pages"][0]["template"]["value"] = value!("Blank");
    assert!(upload::check_identity(&le, &serde_json::to_vec(&wrong_tpl).unwrap()).is_err());

    // 4. Conflicts: duplicate title, missing folder, existing evidence path -> zero writes.
    let writes = cloud.state.lock().unwrap().writes();
    assert!(
        upload::create(
            &client,
            upload::CreateOptions {
                title: "Portrait Notes",
                folder: "",
                pages: 1,
                orientation: "portrait",
                template: "Blank",
                evidence: &dir.path().join("dup.json"),
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .is_err()
    );
    assert_eq!(
        upload::create(
            &client,
            upload::CreateOptions {
                title: "NoFolder",
                folder: "99999999-9999-4999-8999-999999999999",
                pages: 1,
                orientation: "portrait",
                template: "Blank",
                evidence: &dir.path().join("missing-folder.json"),
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .unwrap_err()
        .exit_status(),
        3
    );
    let existing_bytes = std::fs::read(&portrait_ev).unwrap();
    assert!(
        upload::create(
            &client,
            upload::CreateOptions {
                title: "Unique",
                folder: "",
                pages: 1,
                orientation: "portrait",
                template: "Blank",
                evidence: &portrait_ev,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(&portrait_ev).unwrap(), existing_bytes);
    assert_eq!(cloud.state.lock().unwrap().writes(), writes);

    // 5. Commit outcomes: 409 staged (exit 1), 500 commit-unknown (exit 6), corrupt committed (exit 6).
    for (status, corrupt, expected_state, expected_exit, name) in [
        (409, false, UpdateState::Staged, 1, "conflict"),
        (500, false, UpdateState::CommitUnknown, 6, "uncertain"),
        (200, true, UpdateState::Committed, 6, "corrupt"),
    ] {
        let c = Cloud::seeded();
        {
            let mut st = c.state.lock().unwrap();
            st.commit_status = status;
            st.corrupt_after_commit = corrupt;
        }
        let ev_path = dir.path().join(format!("{name}.json"));
        let progress = CommitProgress::default();
        let err = upload::create(
            &c.client(),
            upload::CreateOptions {
                title: name,
                folder: "",
                pages: 1,
                orientation: "portrait",
                template: "Blank",
                evidence: &ev_path,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &progress,
        )
        .await
        .unwrap_err();
        assert_eq!(progress.get(), expected_state);
        assert_eq!(err.exit_status(), expected_exit);
        assert_eq!(
            upload::read_evidence(&ev_path).unwrap().result.state,
            expected_state
        );
    }
}

#[tokio::test]
async fn single_page_push_supports_fresh_pages_conflicts_cas_replace_and_concurrent_edit_rejection()
{
    let cloud = Cloud::seeded();
    let client = cloud.client();
    let dir = tempdir();
    let rm_a = dir.path().join("a.rm");
    let rm_b = dir.path().join("b.rm");
    std::fs::write(&rm_a, RM).unwrap();
    std::fs::write(&rm_b, rmscene::HEADER_V6).unwrap();

    // Create a 2-page native notebook to push onto.
    let ev_path = dir.path().join("nb.json");
    upload::create(
        &client,
        upload::CreateOptions {
            title: "Art Canvas",
            folder: FOLDER,
            pages: 2,
            orientation: "landscape",
            template: "Blank",
            evidence: &ev_path,
        },
        &Output::new(Mode::Agent),
        &mut Vec::new(),
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    let nb = upload::read_evidence(&ev_path).unwrap();
    let nb_id = nb.result.id.clone();
    let p0 = nb.page_ids[0].clone();
    let p1 = nb.page_ids[1].clone();
    let before = cloud.state.lock().unwrap().files(&nb_id);

    // 1. Push onto fresh page 0 by UUID.
    let progress = CommitProgress::default();
    let mut out = Vec::new();
    import::push(
        &client,
        import::PushOptions {
            document: &nb_id,
            source: &rm_a,
            page: 0,
            replace: false,
        },
        &Output::new(Mode::Agent),
        &mut out,
        &progress,
    )
    .await
    .unwrap();
    assert_eq!(progress.get(), UpdateState::Verified);
    let out_text = String::from_utf8(out).unwrap();
    assert!(out_text.contains("state: verified"));
    assert!(out_text.contains(&format!("document_id: {nb_id}")));
    assert!(out_text.contains("page: 0"));
    assert!(out_text.contains(&format!("page_id: {p0}")));
    assert!(out_text.contains(&format!("sha256: {}", remarkable_cloud::content_hash(RM))));
    assert!(!out_text.contains("replaced_sha256:"));
    let after = cloud.state.lock().unwrap().files(&nb_id);
    assert_eq!(after[&format!("{nb_id}/{p0}.rm")], RM);
    assert_eq!(
        after[&format!("{nb_id}.content")],
        before[&format!("{nb_id}.content")]
    );
    assert_eq!(
        after[&format!("{nb_id}.pagedata")],
        before[&format!("{nb_id}.pagedata")]
    );

    // 2. Push onto fresh page 1 by folder/name path with --replace=true (succeeds on empty page too).
    let mut out = Vec::new();
    import::push(
        &client,
        import::PushOptions {
            document: "Folder/Art Canvas",
            source: &rm_b,
            page: 1,
            replace: true,
        },
        &Output::new(Mode::Agent),
        &mut out,
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    let out_text = String::from_utf8(out).unwrap();
    assert!(out_text.contains("state: verified"));
    assert!(!out_text.contains("replaced_sha256:"));
    assert_eq!(
        cloud.state.lock().unwrap().files(&nb_id)[&format!("{nb_id}/{p1}.rm")],
        rmscene::HEADER_V6
    );

    // 3. Metadata-only page 1 can be pushed onto without --replace; occupied page 0 conflicts without --replace.
    let writes = cloud.state.lock().unwrap().writes();
    assert!(
        import::push(
            &client,
            import::PushOptions {
                document: &nb_id,
                source: &rm_b,
                page: 0,
                replace: false,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .is_err()
    );
    assert_eq!(cloud.state.lock().unwrap().writes(), writes);

    // Out-of-bounds page exits 3; collection target exits 1; both do zero writes.
    assert_eq!(
        import::push(
            &client,
            import::PushOptions {
                document: &nb_id,
                source: &rm_a,
                page: 99,
                replace: false,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .unwrap_err()
        .exit_status(),
        3
    );
    assert!(
        import::push(
            &client,
            import::PushOptions {
                document: FOLDER,
                source: &rm_a,
                page: 0,
                replace: false,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .is_err()
    );
    assert_eq!(cloud.state.lock().unwrap().writes(), writes);

    // Replacing metadata-only page 1 without --replace succeeds.
    import::push(
        &client,
        import::PushOptions {
            document: &nb_id,
            source: &rm_a,
            page: 1,
            replace: false,
        },
        &Output::new(Mode::Agent),
        &mut Vec::new(),
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        cloud.state.lock().unwrap().files(&nb_id)[&format!("{nb_id}/{p1}.rm")],
        RM
    );

    // 4. CAS --replace on occupied page 0 reports replaced_sha256 and updates only page 0.
    let mut out = Vec::new();
    import::push(
        &client,
        import::PushOptions {
            document: "Art Canvas",
            source: &rm_b,
            page: 0,
            replace: true,
        },
        &Output::new(Mode::Agent),
        &mut out,
        &CommitProgress::default(),
    )
    .await
    .unwrap();
    let out_text = String::from_utf8(out).unwrap();
    assert!(out_text.contains("state: verified"));
    assert!(out_text.contains(&format!(
        "replaced_sha256: {}",
        remarkable_cloud::content_hash(RM)
    )));
    assert!(out_text.contains(&format!(
        "sha256: {}",
        remarkable_cloud::content_hash(rmscene::HEADER_V6)
    )));
    let files = cloud.state.lock().unwrap().files(&nb_id);
    assert_eq!(files[&format!("{nb_id}/{p0}.rm")], rmscene::HEADER_V6);
    assert_eq!(files[&format!("{nb_id}/{p1}.rm")], RM);

    // 5. Concurrent cloud modification between preflight and prepare_update is rejected before commit.
    let concurrent_bytes = RM.to_vec();
    let mut concurrent_files: Vec<remarkable_cloud::FileUpdate> = files
        .iter()
        .map(|(k, v)| remarkable_cloud::FileUpdate {
            name: k.clone(),
            data: v.clone(),
        })
        .collect();
    for file in &mut concurrent_files {
        if file.name == format!("{nb_id}/{p0}.rm") {
            file.data = concurrent_bytes.clone();
        }
    }
    let commits_before = cloud.state.lock().unwrap().commits();
    {
        let mut st = cloud.state.lock().unwrap();
        let next_read = st.root_reads + 2;
        st.mutate_on_root_read = Some((next_read, nb_id.clone(), concurrent_files));
    }
    let progress = CommitProgress::default();
    let err = import::push(
        &client,
        import::PushOptions {
            document: &nb_id,
            source: &rm_b,
            page: 0,
            replace: true,
        },
        &Output::new(Mode::Agent),
        &mut Vec::new(),
        &progress,
    )
    .await
    .unwrap_err();
    assert_eq!(progress.get(), UpdateState::Staged);
    assert_eq!(err.exit_status(), 1);
    assert!(err.to_string().contains("changed since preflight"), "{err}");
    assert_eq!(cloud.state.lock().unwrap().commits(), commits_before);
    assert_eq!(
        cloud.state.lock().unwrap().files(&nb_id)[&format!("{nb_id}/{p0}.rm")],
        RM
    );

    // 6. Incompatible native page association fails preflight with zero writes.
    let bad_cloud = Cloud::new();
    {
        let mut st = bad_cloud.state.lock().unwrap();
        st.put_item(
            DEST,
            vec![
                remarkable_cloud::FileUpdate {
                    name: format!("{DEST}.metadata"),
                    data: br#"{"type":"DocumentType","visibleName":"Bad","parent":""}"#.to_vec(),
                },
                remarkable_cloud::FileUpdate {
                    name: format!("{DEST}.content"),
                    data: serde_json::to_vec(&content(&["d0"])).unwrap(),
                },
                remarkable_cloud::FileUpdate {
                    name: "d0.rm".into(),
                    data: RM.to_vec(),
                },
            ],
        );
    }
    assert!(
        import::push(
            &bad_cloud.client(),
            import::PushOptions {
                document: DEST,
                source: &rm_b,
                page: 0,
                replace: true,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &CommitProgress::default(),
        )
        .await
        .is_err()
    );
    assert_eq!(bad_cloud.state.lock().unwrap().writes(), 0);

    // 7. Concurrent root generation conflict (409) at commit leaves state staged (exit 1) and preserves cloud bytes.
    //    500 commit failure and post-commit corruption exit 6 with CommitUnknown / Committed.
    for (status, corrupt, expected_state, expected_exit) in [
        (409, false, UpdateState::Staged, 1),
        (500, false, UpdateState::CommitUnknown, 6),
        (200, true, UpdateState::Committed, 6),
    ] {
        let c = Cloud::seeded();
        {
            let mut st = c.state.lock().unwrap();
            st.commit_status = status;
            st.corrupt_after_commit = corrupt;
        }
        let progress = CommitProgress::default();
        let err = import::push(
            &c.client(),
            import::PushOptions {
                document: SOURCE,
                source: &rm_b,
                page: 0,
                replace: true,
            },
            &Output::new(Mode::Agent),
            &mut Vec::new(),
            &progress,
        )
        .await
        .unwrap_err();
        assert_eq!(progress.get(), expected_state);
        assert_eq!(err.exit_status(), expected_exit);
        if status == 409 {
            assert_eq!(
                c.state.lock().unwrap().files(SOURCE)[&format!("{SOURCE}/p0.rm")],
                RM
            );
        }
    }
}

#[test]
fn subprocess_doc_create_and_push_preserve_offline_validation_modes_and_recovery() {
    let cloud = Cloud::seeded();
    let dir = tempdir();
    let rm_a = dir.path().join("page0.rm");
    let rm_b = dir.path().join("page0_v2.rm");
    let bad_rm = dir.path().join("corrupt.rm");
    std::fs::write(&rm_a, RM).unwrap();
    std::fs::write(&rm_b, rmscene::HEADER_V6).unwrap();
    std::fs::write(&bad_rm, b"not-a-v6-rm-file").unwrap();

    // Offline parse errors: usage before single ERR, zero network requests.
    for args in [
        vec!["doc", "create", "--evidence", "e.json"],
        vec![
            "doc",
            "create",
            "--title",
            "X",
            "--pages",
            "0",
            "--evidence",
            "e.json",
        ],
        vec![
            "doc",
            "create",
            "--title",
            "X",
            "--orientation",
            "diagonal",
            "--evidence",
            "e.json",
        ],
        vec!["doc", "push", SOURCE, rm_a.to_str().unwrap()],
        vec!["doc", "push", SOURCE, rm_a.to_str().unwrap(), "--page=-1"],
    ] {
        let res = command(&cloud, dir.path(), &args, true);
        assert_eq!(res.status.code(), Some(1), "{args:?}");
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(err.contains("Usage:"), "{err}");
        assert_eq!(err.matches("ERR:").count(), 1, "{err}");
        assert_eq!(cloud.state.lock().unwrap().requests.len(), 0);
    }

    // Offline stroke file validation ahead of credentials/network: missing file exits 3, corrupt exits 1.
    let missing_rm = command(
        &cloud,
        dir.path(),
        &["doc", "push", SOURCE, "does-not-exist.rm", "--page", "0"],
        true,
    );
    assert_eq!(missing_rm.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&missing_rm.stderr).contains("Usage:"));
    assert_eq!(cloud.state.lock().unwrap().requests.len(), 0);

    let corrupt_rm = command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "push",
            SOURCE,
            bad_rm.to_str().unwrap(),
            "--page",
            "0",
        ],
        true,
    );
    assert_eq!(corrupt_rm.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&corrupt_rm.stderr).contains("Usage:"));
    assert_eq!(cloud.state.lock().unwrap().requests.len(), 0);

    // End-to-end subprocess: create notebook -> upload-check -> inspect -> push -> cat -> conflict -> --replace -> cat.
    let ev = dir.path().join("art.json");
    let created = text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "create",
            "--title",
            "Art Book",
            "--pages",
            "2",
            "--orientation",
            "landscape",
            "--template",
            "Grid small",
            "--evidence",
            ev.to_str().unwrap(),
        ],
        true,
    ));
    assert!(created.contains("file_type: notebook\n"));
    assert!(created.contains("orientation: landscape\n"));
    assert!(created.contains("template: Grid small\n"));
    assert!(created.contains("state: verified\n"));

    let checked = text(&command(
        &cloud,
        dir.path(),
        &["doc", "upload-check", ev.to_str().unwrap()],
        true,
    ));
    assert!(checked.contains("state: verified\n"));
    assert!(checked.contains("file_type: notebook\n"));

    let inspected = text(&command(
        &cloud,
        dir.path(),
        &["doc", "inspect", "Art Book", "--pages"],
        true,
    ));
    assert!(inspected.contains("Format: notebook\nPages: 2\n"));

    let pushed = text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "push",
            "Art Book",
            rm_a.to_str().unwrap(),
            "--page",
            "0",
        ],
        true,
    ));
    assert!(pushed.contains("state: verified\n"));
    assert!(!pushed.contains("replaced_sha256:"));

    let cat_a = command(
        &cloud,
        dir.path(),
        &["doc", "cat", "Art Book", "--page", "0", "--format", "rm"],
        true,
    );
    assert!(cat_a.status.success());
    assert_eq!(cat_a.stdout, RM);

    // Conflict without --replace.
    let conflict = command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "push",
            "Art Book",
            rm_b.to_str().unwrap(),
            "--page",
            "0",
        ],
        true,
    );
    assert_eq!(conflict.status.code(), Some(1));

    // CAS --replace in human mode.
    let replaced = text(&command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "push",
            "Art Book",
            rm_b.to_str().unwrap(),
            "--page",
            "0",
            "--replace",
        ],
        false,
    ));
    assert!(replaced.contains("verified"));
    assert!(replaced.contains("replaced_sha256:"));

    let cat_b = command(
        &cloud,
        dir.path(),
        &["doc", "cat", "Art Book", "--page", "0", "--format", "rm"],
        true,
    );
    assert!(cat_b.status.success());
    assert_eq!(cat_b.stdout, rmscene::HEADER_V6);

    // Uncertain commits exit 6 for both doc create and doc push.
    cloud.state.lock().unwrap().commit_status = 500;
    let failed_create = command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "create",
            "--title",
            "Uncertain NB",
            "--evidence",
            dir.path().join("uncertain-nb.json").to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(failed_create.status.code(), Some(6));
    assert!(String::from_utf8_lossy(&failed_create.stdout).contains("state: commit-unknown"));

    let failed_push = command(
        &cloud,
        dir.path(),
        &[
            "doc",
            "push",
            "Art Book",
            rm_a.to_str().unwrap(),
            "--page",
            "0",
            "--replace",
        ],
        true,
    );
    assert_eq!(failed_push.status.code(), Some(6));
    assert!(String::from_utf8_lossy(&failed_push.stdout).contains("state: commit-unknown"));
}

fn offline_command(dir: &Path, args: &[&str], agent: bool) -> std::process::Output {
    let missing_config = dir.join("no-credentials");
    let missing_pdfium = dir.join("no-pdfium.so");
    Command::new(env!("CARGO_BIN_EXE_remarkable"))
        .args(["--config", missing_config.to_str().unwrap(), "--no-cache"])
        .args(args)
        .env("AGENT", if agent { "1" } else { "0" })
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("PDFIUM_LIB_PATH", missing_pdfium)
        .output()
        .unwrap()
}

fn png_dims(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 24, "PNG too short");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    (
        u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
        u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
    )
}

fn kv(output: &str, key: &str) -> String {
    output
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
        .unwrap_or_else(|| panic!("missing key {key:?} in:\n{output}"))
}

#[test]
fn subprocess_stroke_compile_and_layer_patch_work_offline_in_both_modes() {
    let dir = tempdir();
    let scene_path = dir.path().join("scene.json");
    let scene_json = value!({
        "profile": "paper-pro",
        "orientation": "portrait",
        "coordinate_space": "native",
        "brushes": {
            "ink": { "tool": "fineliner", "tier": "medium", "color": { "named": "black" } },
            "accent": { "tool": "fineliner", "tier": "thick", "color": { "named": "blue" } }
        },
        "layers": [
            {
                "name": "Base",
                "elements": [
                    { "type": "rect", "x": -300.0, "y": 200.0, "width": 600.0, "height": 400.0, "brush": "ink" }
                ]
            },
            {
                "name": "Detail",
                "elements": [
                    { "type": "circle", "center": [0.0, 400.0], "radius": 120.0, "brush": "accent" }
                ]
            }
        ]
    });
    std::fs::write(&scene_path, serde_json::to_vec_pretty(&scene_json).unwrap()).unwrap();

    for agent in [true, false] {
        let out_rm = dir.path().join(format!("nested-{agent}/compiled.rm"));
        let out = text(&offline_command(
            dir.path(),
            &[
                "stroke",
                "compile",
                scene_path.to_str().unwrap(),
                "-o",
                out_rm.to_str().unwrap(),
            ],
            agent,
        ));
        assert_eq!(kv(&out, "output"), out_rm.display().to_string());
        assert_eq!(kv(&out, "layers"), "2");
        assert!(kv(&out, "strokes").parse::<usize>().unwrap() >= 2);
        assert!(kv(&out, "points").parse::<usize>().unwrap() > 10);
        let bytes = std::fs::read(&out_rm).unwrap();
        assert_eq!(kv(&out, "bytes"), bytes.len().to_string());
        assert_eq!(kv(&out, "within_budget"), "true");
        assert!(rmscene::parse(&bytes).is_ok());
    }

    // Patch only Detail layer; verify Base layer stays intact while Detail updates.
    let base_rm = dir.path().join("nested-true/compiled.rm");
    let before_layers =
        remarkable_ink::extract_layers_from_rm(&std::fs::read(&base_rm).unwrap()).unwrap();
    assert_eq!(before_layers.len(), 2);
    assert_eq!(before_layers[0].name, "Base");
    assert_eq!(before_layers[1].name, "Detail");

    let patch_scene_path = dir.path().join("patch-scene.json");
    let patch_scene_json = value!({
        "profile": "paper-pro",
        "orientation": "portrait",
        "coordinate_space": "native",
        "brushes": {
            "red": { "tool": "fineliner", "tier": "thin", "color": { "named": "red" } }
        },
        "budget": {
            "max_strokes": 50,
            "max_points": 5000,
            "max_bytes": 100000
        },
        "layers": [
            {
                "name": "Detail",
                "elements": [
                    { "type": "polyline", "points": [[-200.0, 250.0], [200.0, 550.0]], "brush": "red" },
                    { "type": "polyline", "points": [[200.0, 250.0], [-200.0, 550.0]], "brush": "red" }
                ]
            }
        ]
    });
    std::fs::write(
        &patch_scene_path,
        serde_json::to_vec_pretty(&patch_scene_json).unwrap(),
    )
    .unwrap();

    let patched_rm = dir.path().join("patched.rm");
    let patch_out = text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            patch_scene_path.to_str().unwrap(),
            "-o",
            patched_rm.to_str().unwrap(),
            "--layer",
            "Detail",
            "--patch",
            base_rm.to_str().unwrap(),
        ],
        true,
    ));
    assert_eq!(kv(&patch_out, "output"), patched_rm.display().to_string());
    assert_eq!(kv(&patch_out, "layer"), "Detail");
    assert_eq!(kv(&patch_out, "layers"), "2");
    assert_eq!(kv(&patch_out, "within_budget"), "true");
    let after_layers =
        remarkable_ink::extract_layers_from_rm(&std::fs::read(&patched_rm).unwrap()).unwrap();
    assert_eq!(after_layers.len(), 2);
    assert_eq!(after_layers[0], before_layers[0]);
    assert_eq!(after_layers[1].name, "Detail");
    assert_eq!(after_layers[1].strokes.len(), 2);
    assert_ne!(after_layers[1], before_layers[1]);

    // Tight budget on patch reports within_budget: false when total scene exceeds caps.
    let tight_scene_path = dir.path().join("tight-scene.json");
    let tight_scene_json = value!({
        "profile": "paper-pro",
        "orientation": "portrait",
        "brushes": {
            "red": { "tool": "fineliner", "tier": "thin", "color": { "named": "red" } }
        },
        "budget": {
            "max_strokes": 1,
            "max_points": 2,
            "max_bytes": 10
        },
        "layers": [
            {
                "name": "Detail",
                "elements": [
                    { "type": "polyline", "points": [[-100.0, 250.0], [100.0, 550.0]], "brush": "red" }
                ]
            }
        ]
    });
    std::fs::write(
        &tight_scene_path,
        serde_json::to_vec_pretty(&tight_scene_json).unwrap(),
    )
    .unwrap();
    let tight_rm = dir.path().join("tight.rm");
    let tight_out = text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            tight_scene_path.to_str().unwrap(),
            "-o",
            tight_rm.to_str().unwrap(),
            "--layer",
            "Detail",
            "--patch",
            base_rm.to_str().unwrap(),
        ],
        true,
    ));
    assert_eq!(kv(&tight_out, "within_budget"), "false");

    // Invocation errors show Usage first; runtime errors omit Usage.
    for args in [
        vec![
            "stroke",
            "compile",
            scene_path.to_str().unwrap(),
            "-o",
            "x.rm",
            "--layer",
            "Detail",
        ],
        vec![
            "stroke",
            "compile",
            scene_path.to_str().unwrap(),
            "-o",
            "x.rm",
            "--patch",
            base_rm.to_str().unwrap(),
        ],
    ] {
        let failed = offline_command(dir.path(), &args, true);
        assert_eq!(failed.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains("Usage:"), "{stderr}");
        assert_eq!(stderr.matches("ERR:").count(), 1, "{stderr}");
    }

    let missing_scene = offline_command(
        dir.path(),
        &["stroke", "compile", "missing-scene.json", "-o", "out.rm"],
        true,
    );
    assert_eq!(missing_scene.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&missing_scene.stderr).contains("Usage:"));

    let missing_patch = offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            scene_path.to_str().unwrap(),
            "-o",
            "out.rm",
            "--layer",
            "Detail",
            "--patch",
            "missing-base.rm",
        ],
        true,
    );
    assert_eq!(missing_patch.status.code(), Some(3));

    let unknown_layer = offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            scene_path.to_str().unwrap(),
            "-o",
            "out.rm",
            "--layer",
            "Missing",
            "--patch",
            base_rm.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(unknown_layer.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&unknown_layer.stderr).contains("Usage:"));

    let bad_utf8 = dir.path().join("bad-utf8.json");
    std::fs::write(&bad_utf8, [0xff, 0xfe]).unwrap();
    let bad_utf8_res = offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            bad_utf8.to_str().unwrap(),
            "-o",
            "out.rm",
        ],
        true,
    );
    assert_eq!(bad_utf8_res.status.code(), Some(1));
}

#[test]
fn subprocess_stroke_render_swatch_and_trace_work_offline_in_both_modes() {
    let dir = tempdir();

    // Build a multi-layer .rm scene for render and trace tests.
    let scene_path = dir.path().join("art.json");
    let scene_json = value!({
        "profile": "paper-pro",
        "orientation": "portrait",
        "brushes": {
            "ink": { "tool": "fineliner", "tier": "thick", "color": { "named": "black" } },
            "wash": { "tool": "shader", "tier": "thick", "color": { "rgba": { "r": 40, "g": 120, "b": 210, "a": 120 } } }
        },
        "layers": [
            {
                "name": "Base",
                "elements": [
                    { "type": "rect", "x": -350.0, "y": 250.0, "width": 700.0, "height": 500.0, "brush": "ink" }
                ]
            },
            {
                "name": "Accent",
                "elements": [
                    { "type": "circle", "center": [0.0, 500.0], "radius": 180.0, "brush": "wash" }
                ]
            }
        ]
    });
    std::fs::write(&scene_path, serde_json::to_vec(&scene_json).unwrap()).unwrap();
    let art_rm = dir.path().join("art.rm");
    text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "compile",
            scene_path.to_str().unwrap(),
            "-o",
            art_rm.to_str().unwrap(),
        ],
        true,
    ));

    // stroke render defaults (remarkable2 portrait native 1404x1872) in both agent and human modes.
    for agent in [true, false] {
        let png_path = dir.path().join(format!("default-{agent}.png"));
        let out = text(&offline_command(
            dir.path(),
            &[
                "stroke",
                "render",
                art_rm.to_str().unwrap(),
                "-o",
                png_path.to_str().unwrap(),
            ],
            agent,
        ));
        assert!(out.contains(if agent { "OK:" } else { "[OK]" }), "{out}");
        assert_eq!(kv(&out, "output"), png_path.display().to_string());
        assert_eq!(kv(&out, "width"), "1404");
        assert_eq!(kv(&out, "height"), "1872");
        let bytes = std::fs::read(&png_path).unwrap();
        assert_eq!(kv(&out, "bytes"), bytes.len().to_string());
        assert_eq!(png_dims(&bytes), (1404, 1872));
    }

    // stroke render with overlays, profile, orientation, DPI, background, repeatable layers, and crop.
    let overlay_png = dir.path().join("overlay.png");
    let overlay_out = text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            overlay_png.to_str().unwrap(),
            "--profile",
            "paper-pro",
            "--orientation",
            "landscape",
            "--dpi",
            "72",
            "--background",
            "transparent",
            "--grid",
            "--margins",
        ],
        true,
    ));
    let (ow, oh) = png_dims(&std::fs::read(&overlay_png).unwrap());
    assert!(
        ow > oh,
        "landscape render must be wider than tall: {ow}x{oh}"
    );
    assert_eq!(kv(&overlay_out, "width"), ow.to_string());

    let one_layer_png = dir.path().join("base-only.png");
    text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            one_layer_png.to_str().unwrap(),
            "--dpi",
            "72",
            "--background",
            "white",
            "--layer",
            "Base",
        ],
        true,
    ));
    let two_layer_png = dir.path().join("both-layers.png");
    text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            two_layer_png.to_str().unwrap(),
            "--dpi",
            "72",
            "--background",
            "white",
            "--layer",
            "Base",
            "--layer",
            "Accent",
        ],
        true,
    ));
    assert_ne!(
        std::fs::read(&one_layer_png).unwrap(),
        std::fs::read(&two_layer_png).unwrap()
    );

    let crop_png = dir.path().join("crop.png");
    text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            crop_png.to_str().unwrap(),
            "--profile",
            "paper-pro-move",
            "--dpi",
            "132",
            "--crop",
            "-200,100,400,200",
        ],
        true,
    ));
    let (cw, ch) = png_dims(&std::fs::read(&crop_png).unwrap());
    assert_eq!(cw, 200);
    assert_eq!(ch, 100);

    // stroke render error paths.
    let bad_crop = offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            "bad.png",
            "--crop",
            "0,0,0,10",
        ],
        true,
    );
    assert_eq!(bad_crop.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_crop.stderr).contains("Usage:"));

    let missing_rm = offline_command(
        dir.path(),
        &["stroke", "render", "missing.rm", "-o", "bad.png"],
        true,
    );
    assert_eq!(missing_rm.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&missing_rm.stderr).contains("Usage:"));

    let corrupt_rm = dir.path().join("corrupt.rm");
    std::fs::write(&corrupt_rm, b"not-a-valid-rm-file").unwrap();
    let corrupt_res = offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            corrupt_rm.to_str().unwrap(),
            "-o",
            "bad.png",
        ],
        true,
    );
    assert_eq!(corrupt_res.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&corrupt_res.stderr).contains("Usage:"));

    // stroke swatch across all profiles and both orientations.
    for (profile, orientation, agent) in [
        ("remarkable2", "portrait", true),
        ("paper-pro", "landscape", false),
        ("paper-pro-move", "portrait", true),
    ] {
        let swatch_rm = dir
            .path()
            .join(format!("swatch-{profile}-{orientation}.rm"));
        let out = text(&offline_command(
            dir.path(),
            &[
                "stroke",
                "swatch",
                "-o",
                swatch_rm.to_str().unwrap(),
                "--profile",
                profile,
                "--orientation",
                orientation,
            ],
            agent,
        ));
        assert_eq!(kv(&out, "output"), swatch_rm.display().to_string());
        assert_eq!(kv(&out, "profile"), profile);
        assert_eq!(kv(&out, "orientation"), orientation);
        assert!(kv(&out, "layers").parse::<usize>().unwrap() >= 5);
        assert!(!kv(&out, "layer_names").is_empty());
        assert!(kv(&out, "strokes").parse::<usize>().unwrap() > 10);
        assert!(kv(&out, "points").parse::<usize>().unwrap() > 50);
        let bytes = std::fs::read(&swatch_rm).unwrap();
        assert_eq!(kv(&out, "bytes"), bytes.len().to_string());
        assert!(rmscene::parse(&bytes).is_ok());
    }
    let missing_profile = offline_command(dir.path(), &["stroke", "swatch", "-o", "s.rm"], true);
    assert_eq!(missing_profile.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_profile.stderr).contains("Usage:"));

    // stroke trace using our rendered PNG across presets, profiles, fit modes, budgets, and seed determinism.
    let source_png = dir.path().join("trace-input.png");
    text(&offline_command(
        dir.path(),
        &[
            "stroke",
            "render",
            art_rm.to_str().unwrap(),
            "-o",
            source_png.to_str().unwrap(),
            "--profile",
            "paper-pro",
            "--dpi",
            "36",
            "--background",
            "white",
        ],
        true,
    ));

    for (preset, profile, orientation, fit, agent) in [
        ("line-art", "remarkable2", "portrait", "contain", true),
        ("pencil-sketch", "paper-pro", "landscape", "cover", false),
        ("painterly", "paper-pro", "portrait", "contain", true),
        ("color-wash", "paper-pro-move", "portrait", "contain", true),
    ] {
        let traced_rm = dir.path().join(format!("trace-{preset}.rm"));
        let out = text(&offline_command(
            dir.path(),
            &[
                "stroke",
                "trace",
                source_png.to_str().unwrap(),
                "-o",
                traced_rm.to_str().unwrap(),
                "--preset",
                preset,
                "--profile",
                profile,
                "--orientation",
                orientation,
                "--fit",
                fit,
                "--max-strokes",
                "25",
                "--max-points",
                "600",
                "--seed",
                "42",
            ],
            agent,
        ));
        assert_eq!(kv(&out, "output"), traced_rm.display().to_string());
        assert_eq!(kv(&out, "preset"), preset);
        assert_eq!(kv(&out, "profile"), profile);
        assert_eq!(kv(&out, "orientation"), orientation);
        assert!(kv(&out, "layers").parse::<usize>().unwrap() >= 1);
        assert!(kv(&out, "strokes").parse::<usize>().unwrap() <= 25);
        assert!(kv(&out, "points").parse::<usize>().unwrap() <= 600);
        assert_eq!(kv(&out, "within_budget"), "true");
        let bytes = std::fs::read(&traced_rm).unwrap();
        assert_eq!(kv(&out, "bytes"), bytes.len().to_string());
        assert!(rmscene::parse(&bytes).is_ok());
    }

    // Same seed produces byte-identical traced output.
    let seed_a = dir.path().join("seed-a.rm");
    let seed_b = dir.path().join("seed-b.rm");
    for out_path in [&seed_a, &seed_b] {
        text(&offline_command(
            dir.path(),
            &[
                "stroke",
                "trace",
                source_png.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
                "--preset",
                "line-art",
                "--max-strokes",
                "20",
                "--seed",
                "1337",
            ],
            true,
        ));
    }
    assert_eq!(
        std::fs::read(&seed_a).unwrap(),
        std::fs::read(&seed_b).unwrap()
    );

    // stroke trace error paths.
    let missing_img = offline_command(
        dir.path(),
        &["stroke", "trace", "missing-image.png", "-o", "out.rm"],
        true,
    );
    assert_eq!(missing_img.status.code(), Some(3));
    assert!(!String::from_utf8_lossy(&missing_img.stderr).contains("Usage:"));

    let corrupt_img = dir.path().join("corrupt.png");
    std::fs::write(&corrupt_img, b"not-a-png").unwrap();
    let corrupt_img_res = offline_command(
        dir.path(),
        &[
            "stroke",
            "trace",
            corrupt_img.to_str().unwrap(),
            "-o",
            "out.rm",
        ],
        true,
    );
    assert_eq!(corrupt_img_res.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&corrupt_img_res.stderr).contains("Usage:"));
}
