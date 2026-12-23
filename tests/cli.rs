#![cfg(unix)]
use cli_command_kit::Mode;
use std::{io::Write, path::Path, process::Command, sync::Arc};
use tag_track_cli::{CancellationToken, cli};
fn temp() -> tempfile::TempDir {
    tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/.tmp")).unwrap()
}
fn binary() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tag-track"));
    c.env("AGENT", "0")
        .env(
            "XDG_DATA_HOME",
            concat!(env!("CARGO_MANIFEST_DIR"), "/.tmp/data"),
        )
        .env(
            "XDG_CACHE_HOME",
            concat!(env!("CARGO_MANIFEST_DIR"), "/.tmp/cache"),
        )
        .env_remove("TAG_TRACK_RUST_RELEASE_BASE_URL")
        .env_remove("TAG_TRACK_RUST_RELEASE_OWNER")
        .env_remove("TAG_TRACK_RUST_RELEASE_REPO")
        .env_remove("TAG_TRACK_PROGRESS_TARGET")
        .env_remove("TAG_TRACK_FIXTURE")
        .env_remove("TAG_TRACK_FIXTURE_STATE")
        .env_remove("TAG_TRACK_FIXTURE_COVER_URL");
    c
}
struct Broken;
impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("broken output"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
#[test]
fn native_help_version_skill_and_validation() {
    for mode in [Mode::Human, Mode::Agent] {
        for path in [
            vec![],
            vec!["track"],
            vec!["track", "update"],
            vec!["track", "inspect"],
            vec!["artwork"],
            vec!["artwork", "embed"],
            vec!["dependencies"],
            vec!["dependencies", "check"],
            vec!["dependencies", "install"],
            vec!["dependencies", "update"],
            vec!["self"],
            vec!["self", "upgrade"],
            vec!["skill"],
        ] {
            let mut args = vec!["tag-track"];
            args.extend(path);
            args.push("--help");
            let error = cli::command(mode)
                .unwrap()
                .try_get_matches_from(args)
                .unwrap_err();
            assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
            assert_eq!(error.to_string().starts_with("ALERT:"), mode == Mode::Agent);
        }
        let options = cli::help_options();
        let matches = cli::command(mode)
            .unwrap()
            .try_get_matches_from(["tag-track", "skill"])
            .unwrap();
        let mut bytes = Vec::new();
        assert!(
            cli_command_kit::write_skill(
                &cli::command(mode).unwrap(),
                &matches,
                &options,
                &mut bytes
            )
            .unwrap()
        );
        assert_eq!(bytes, INSTALL_TEXT.as_bytes());
        assert!(
            cli_command_kit::write_skill(
                &cli::command(mode).unwrap(),
                &matches,
                &options,
                &mut Broken
            )
            .is_err()
        );
    }
    for args in [
        vec!["skill", "extra"],
        vec!["--force"],
        vec!["track", "update", "--force"],
    ] {
        let mut all = vec!["tag-track"];
        all.extend(args);
        assert!(
            cli::command(Mode::Agent)
                .unwrap()
                .try_get_matches_from(all)
                .is_err()
        );
    }
    let version = binary().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        version.stdout,
        concat!(env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
    let empty = binary().env("AGENT", "1").output().unwrap();
    assert!(
        empty.status.success(),
        "{}",
        String::from_utf8_lossy(&empty.stderr)
    );
    assert!(empty.stdout.starts_with(b"ALERT:"));
    let skill = binary().args(["skill"]).output().unwrap();
    assert!(skill.status.success());
    assert_eq!(skill.stdout, INSTALL_TEXT.as_bytes());
    let help = binary()
        .env("AGENT", "1")
        .args(["help", "track", "inspect"])
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(help.stdout.starts_with(b"ALERT:"));
}
#[test]
fn releases_default_to_the_published_repository() {
    let channel = cli::release_channel([None, None, None])
        .unwrap()
        .channel
        .unwrap();
    assert_eq!(
        (channel.owner.as_str(), channel.repository.as_str()),
        ("alexgorbatchev", "tag-track-cli")
    );
    assert!(cli::release_channel([Some("http://127.0.0.1".into()), None, None]).is_err());
    assert!(
        cli::release_channel([
            Some("http://example.com".into()),
            Some("owner".into()),
            Some("repo".into())
        ])
        .is_err()
    );
    let output = binary()
        .env("TAG_TRACK_RUST_RELEASE_OWNER", "owner")
        .args(["self", "update"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("ERR:")
            .count(),
        1
    );
    assert!(output.stdout.is_empty());
}
#[test]
fn upgrade_results_are_structured_or_readable() {
    use cli_deps::{Error, Update};
    let report = |update, json, mode| {
        let mut bytes = Vec::new();
        let result = cli::report_upgrade(update, "1.0.0", json, mode, &mut bytes);
        (result.is_ok(), String::from_utf8(bytes).unwrap())
    };
    let current = || Ok(Update::Current("1.0.0".into()));
    let installed = || Ok(Update::Installed("1.1.0".into()));
    for (update, json, mode, ok, text) in [
        (
            current(),
            true,
            Mode::Agent,
            true,
            "{\"status\":\"current\",\"version\":\"1.0.0\"}\n",
        ),
        (
            installed(),
            true,
            Mode::Human,
            true,
            "{\"status\":\"ok\",\"version\":\"1.1.0\"}\n",
        ),
        (
            Err(Error::Message("offline".into())),
            true,
            Mode::Human,
            false,
            "{\"status\":\"error\",\"version\":\"1.0.0\",\"error\":\"offline\"}\n",
        ),
        (
            Err(Error::Message("offline".into())),
            false,
            Mode::Human,
            false,
            "",
        ),
        (
            current(),
            false,
            Mode::Agent,
            true,
            "upgrade: current\nversion: 1.0.0\n",
        ),
        (
            installed(),
            false,
            Mode::Agent,
            true,
            "upgrade: ok\nversion: 1.1.0\n",
        ),
        (
            current(),
            false,
            Mode::Human,
            true,
            "tag-track is already up to date (version 1.0.0).\n",
        ),
        (
            installed(),
            false,
            Mode::Human,
            true,
            "Successfully upgraded tag-track to version 1.1.0!\n",
        ),
    ] {
        assert_eq!(report(update, json, mode), (ok, text.to_owned()));
    }
}
fn install_script(path: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path.join(name), "#!/bin/sh\nprintf '9.0.0\\n'\n").unwrap();
    std::fs::set_permissions(path.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
}
fn manager(path: &Path, install: bool) -> cli_deps::Manager {
    let mut dependency = cli_deps::Dependency::new("ffmpeg", "4.4");
    dependency.installer = Some(Arc::new(cli_deps::InstallerFn(
        move |path: std::path::PathBuf, _: CancellationToken| async move {
            if install {
                install_script(&path, "ffmpeg");
            }
            Ok(())
        },
    )));
    cli_deps::Manager::new(cli_deps::Config {
        dependencies: vec![dependency],
        bin_dir: Some(path.to_owned()),
        runner: Some(Arc::new(cli_deps::ProcessRunner {
            path: Some(path.as_os_str().to_owned()),
            ..Default::default()
        })),
        search_path: Some(path.as_os_str().to_owned()),
        ..Default::default()
    })
    .unwrap()
}
#[tokio::test]
async fn dependencies_install_recheck_and_keep_noninteractive_consent_explicit() {
    let tmp = temp();
    let m = manager(tmp.path(), true);
    let token = CancellationToken::new();
    assert!(cli::ensure(&m, false, Mode::Agent, &token).await.is_err());
    cli::ensure(&m, true, Mode::Agent, &token).await.unwrap();
    cli::ensure(&m, false, Mode::Human, &token).await.unwrap();
    for args in [
        vec!["dependencies"],
        vec!["dependencies", "check"],
        vec!["dependencies", "install"],
        vec!["dependencies", "install", "ffmpeg"],
        vec!["dependencies", "update"],
        vec!["dependencies", "update", "ffmpeg"],
    ] {
        let mut all = vec!["tag-track"];
        all.extend(args);
        let matches = cli::command(Mode::Agent)
            .unwrap()
            .try_get_matches_from(all)
            .unwrap();
        let sub = matches.subcommand().unwrap().1;
        for (json, mode) in [
            (false, Mode::Agent),
            (false, Mode::Human),
            (true, Mode::Agent),
        ] {
            let mut output = Vec::new();
            cli::dependencies(&m, sub, json, mode, &token, &mut output)
                .await
                .unwrap();
            assert!(!output.is_empty());
        }
        if sub.subcommand().is_some_and(|(verb, _)| verb == "update") {
            let mut output = Vec::new();
            cli::dependencies(&m, sub, true, Mode::Agent, &token, &mut output)
                .await
                .unwrap();
            let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(report["status"], "ok");
            assert_eq!(report["changed"], serde_json::json!(["ffmpeg"]));
            assert_eq!(report["dependencies"][0]["detectedVersion"], "9.0.0");
            assert_eq!(report["dependencies"][0]["minVersion"], "4.4");
        }
    }
    let parse = |args: &[&str]| {
        cli::command(Mode::Agent)
            .unwrap()
            .try_get_matches_from(args)
            .unwrap()
    };
    let check = parse(&["tag-track", "deps", "check"]);
    let check = check.subcommand().unwrap().1;
    assert!(
        cli::dependencies(&m, check, false, Mode::Agent, &token, &mut Broken)
            .await
            .is_err()
    );
    let bad = temp();
    let m = manager(bad.path(), false);
    assert!(
        cli::ensure(&m, true, Mode::Agent, &token).await.is_err(),
        "installer success cannot prove the tool is available"
    );
    for (json, mode, text) in [
        (
            false,
            Mode::Agent,
            "ffmpeg: missing\nstatus: error\nerror: required dependencies: ffmpeg (not installed, required >= 4.4)\n",
        ),
        (
            false,
            Mode::Human,
            "ffmpeg: missing in $PATH [FAIL] - executable not found\n",
        ),
        (true, Mode::Agent, "\"status\":\"error\""),
    ] {
        let mut output = Vec::new();
        assert!(
            cli::dependencies(&m, check, json, mode, &token, &mut output)
                .await
                .is_err()
        );
        let output = String::from_utf8(output).unwrap();
        let expected = text.split(" - ").next().unwrap();
        assert!(output.contains(expected), "{output}");
    }
    let unknown = parse(&["tag-track", "dependencies", "get", "unknown"]);
    let unknown = unknown.subcommand().unwrap().1;
    let mut output = Vec::new();
    assert!(
        cli::dependencies(&m, unknown, true, Mode::Agent, &token, &mut output)
            .await
            .is_err()
    );
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(report["status"], "error");
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("unknown dependency")
    );
    assert!(
        cli::dependencies(&m, unknown, false, Mode::Agent, &token, &mut Vec::new())
            .await
            .is_err()
    );
}
#[test]
fn rendering_handles_modes_and_write_errors() {
    let metadata = audio_metadata::metadata::Metadata {
        artist: "Artist".into(),
        title: format!(
            "Song from [{}]",
            dirs::home_dir().unwrap().join("Music").display()
        ),
        album: "Album".into(),
        release_date: "2021-03-04".into(),
        cover_url: "https://example.com/cover.jpg".into(),
        provider: "Fixture".into(),
        ..Default::default()
    };
    for mode in [Mode::Human, Mode::Agent] {
        for dry_run in [false, true] {
            let outcome = tag_track_cli::Outcome {
                source: dirs::home_dir().unwrap().join("Music/source.flac"),
                path: dirs::home_dir().unwrap().join("Music/song.flac"),
                metadata: metadata.clone(),
                lookup: None,
                comment: None,
                dry_run,
                warning: None,
            };
            let options = tag_track_cli::Options::default();
            let mut bytes = Vec::new();
            cli::print_outcome(&outcome, &options, mode, &mut bytes).unwrap();
            let text = String::from_utf8(bytes).unwrap();
            let shown = if dry_run {
                "~/Music/source.flac"
            } else {
                "~/Music/song.flac"
            };
            assert!(text.contains(shown), "{text}");
            assert!(text.contains("Song from [~/Music]"));
            assert!(text.contains("Album"));
            assert!(text.contains("2021"));
            assert!(text.contains("Fixture"));
            assert_eq!(text.contains("https://example.com/cover.jpg"), dry_run);
            assert!(cli::print_outcome(&outcome, &options, mode, &mut Broken).is_err());
        }
    }
    let info = audio_metadata::inspect::Inspection::default();
    assert!(cli::print_inspection(&info, Mode::Human, &mut Broken).is_err());
}

#[test]
fn native_cli_pipeline_progress_inspection_artwork_and_partial_failure() {
    let tmp = temp();
    let source = tmp.path().join("Artist - Song.flac");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "flac"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let cache = audio_metadata::cache::Cache::new(tmp.path().join("cache/tag-track"), true);
    let key = format!(
        "{}:Artist - Song:Artist:Song",
        audio_metadata::cache::Cache::file_key(&source).unwrap()
    );
    cache
        .put(
            "metadata",
            &key,
            &tag_track_cli::identify::Identity {
                metadata: audio_metadata::metadata::Metadata {
                    title: "Song".into(),
                    artist: "Artist".into(),
                    album: "Album".into(),
                    release_date: "2021-03-04".into(),
                    provider: "Fixture cache".into(),
                    ..Default::default()
                },
                lookup: tag_track_cli::identify::Lookup::Audio,
            },
            std::time::Duration::from_secs(60),
        )
        .unwrap();
    let tagged = tmp.path().join("tagged");
    let verbose = binary()
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        .args(["--dry-run", "--verbose"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(verbose.status.success());
    let diagnostics = String::from_utf8(verbose.stderr).unwrap();
    assert!(diagnostics.contains("Processing:"));
    assert!(diagnostics.contains("Metadata source: Fixture cache [cached]"));
    let output = binary()
        .env("AGENT", "1")
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        .arg(&source)
        .arg("--out-dir")
        .arg(&tagged)
        .args(["--comment", "Chosen comment"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("output:"));
    for mode in ["0", "1"] {
        let result = binary()
            .env("AGENT", mode)
            .args(["track", "inspect"])
            .arg(tagged.join("Artist - Song.flac"))
            .output()
            .unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        let (comment, date) = if mode == "1" {
            ("\ncomment: Chosen comment\n", "\ndate: 2021-03-04\n")
        } else {
            ("  Comment: Chosen comment\n", "  Date / Year: 2021-03-04\n")
        };
        assert!(text.contains(comment) && text.contains(date), "{text}");
    }
    let preview = binary()
        .env("AGENT", "1")
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        .env("TAG_TRACK_PROGRESS_TARGET", "stdout")
        .args(["track", "update", "--dry-run"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let events: Vec<serde_json::Value> = String::from_utf8(preview.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.last().unwrap()["result"]["status"], "dry_run");
    let mut child = binary()
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        .args(["--dry-run", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "working\nDONE: {}",
        source.display()
    )
    .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("[DRY RUN - file was not modified]"));
    let partial = binary()
        .args(["track", "inspect"])
        .arg(&source)
        .arg(tmp.path().join("missing.flac"))
        .output()
        .unwrap();
    assert_eq!(partial.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&partial.stdout).contains("Cover Art: none"));
    assert_eq!(
        String::from_utf8_lossy(&partial.stderr)
            .matches("ERR:")
            .count(),
        1
    );
    let cover = tmp.path().join("cover.png");
    image::RgbImage::new(20, 10).save(&cover).unwrap();
    let embed = binary()
        .args(["artwork", "embed"])
        .arg(&source)
        .arg("--artwork")
        .arg(&cover)
        .arg("--out-dir")
        .arg(tmp.path().join("art"))
        .output()
        .unwrap();
    assert!(
        embed.status.success(),
        "{}",
        String::from_utf8_lossy(&embed.stderr)
    );
    let inspection = binary()
        .args(["track", "inspect"])
        .arg(tmp.path().join("art/Artist - Song.flac"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&inspection.stdout).contains("Cover Art: 1400x1400 (1:1 square)")
    );
    let error = binary()
        .env("TAG_TRACK_PROGRESS_TARGET", "invalid")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(error.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&error.stderr)
            .matches("ERR:")
            .count(),
        1
    );
    let batch = binary()
        .env("TAG_TRACK_PROGRESS_TARGET", "stdout")
        .arg(tmp.path().join("missing.flac"))
        .output()
        .unwrap();
    assert_eq!(batch.status.code(), Some(1));
    let event: serde_json::Value = serde_json::from_slice(&batch.stdout).unwrap();
    assert_eq!(event["type"], "error");
    assert_eq!(event["phase"], "identify");
    assert_eq!(event["error"], "file not found or is directory");
}

#[test]
fn prepared_artwork_keeps_rectangular_dimensions() {
    let tmp = temp();
    let audio = tmp.path().join("track.flac");
    let fixture = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=0.2",
            "-metadata",
            "album=Original album",
        ])
        .arg(&audio)
        .output()
        .unwrap();
    assert!(
        fixture.status.success(),
        "{}",
        String::from_utf8_lossy(&fixture.stderr)
    );

    let cover = tmp.path().join("rectangular.png");
    image::RgbImage::new(41, 29).save(&cover).unwrap();
    let embedded = binary()
        .args(["artwork", "embed", "--prepared-artwork", "--in-place"])
        .arg("--artwork")
        .arg(&cover)
        .arg(&audio)
        .output()
        .unwrap();
    assert!(
        embedded.status.success(),
        "{}",
        String::from_utf8_lossy(&embedded.stderr)
    );

    let inspected = binary()
        .args(["--json", "track", "inspect"])
        .arg(&audio)
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let tags = &result["results"][0]["inspection"];
    assert_eq!(tags["artwork_width"], 41);
    assert_eq!(tags["artwork_height"], 29);
    assert_eq!(tags["album"], "Original album");
}

#[test]
fn pending_stdin_signal_cancels_process_without_runtime_hang() {
    let mut child = binary()
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(130));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cancellation must finish runtime teardown"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn usage_guide_covers_live_commands_and_skill_location() {
    let text = [
        include_str!("../skills/tag-track/SKILL.md"),
        include_str!("../skills/tag-track/references/commands.md"),
        include_str!("../skills/tag-track/references/operations.md"),
    ]
    .join("\n");
    let missing = cli_command_kit::skill_omissions(
        &cli::command(Mode::Agent).unwrap(),
        &cli::help_options(),
        &text,
    );
    assert!(missing.is_empty(), "{}", missing.join("\n"));
    assert!(include_str!("../skills/tag-track/SKILL.md").contains("name: tag-track\n"));
    assert!(INSTALL_TEXT.contains("/skills/tag-track\n"));
}

#[test]
fn native_artwork_path_rejects_json_before_any_output_commit() {
    use std::os::unix::ffi::OsStringExt;
    let tmp = temp();
    let source = tmp
        .path()
        .join(std::ffi::OsString::from_vec(b"native-\xff.flac".to_vec()));
    let output = binary()
        .env("TAG_TRACK_PROGRESS_TARGET", "stdout")
        .args(["artwork", "embed", "--artwork", "missing.png"])
        .arg(&source)
        .arg("--out-dir")
        .arg(tmp.path().join("out"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("requires UTF-8"));
    assert!(!tmp.path().join("out").exists());
    let output = binary().args(["dependencies", "check"]).output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("All dependencies met."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_current_release_channel_runs_native_self_updater_offline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = axum::Router::new().fallback(axum::routing::any(|| async {
        (
            axum::http::StatusCode::FOUND,
            [(
                "location",
                concat!("/owner/repo/releases/tag/v", env!("CARGO_PKG_VERSION")),
            )],
        )
    }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = binary()
        .env(
            "TAG_TRACK_RUST_RELEASE_BASE_URL",
            format!("http://{address}"),
        )
        .env("TAG_TRACK_RUST_RELEASE_OWNER", "owner")
        .env("TAG_TRACK_RUST_RELEASE_REPO", "repo")
        .args(["self", "upgrade"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "Checking for newer tag-track release (current version: {version})...\ntag-track is already up to date (version {version}).\n"
        )
    );
    server.abort();
}

const INSTALL_TEXT: &str = "Install the tag-track skill using the Skills CLI:\n\n  npx skills add alexgorbatchev/tag-track-cli --skill tag-track\n\nSkill:\n\n  https://github.com/alexgorbatchev/tag-track-cli/tree/main/skills/tag-track\n";

#[test]
fn shared_cli_commands_expose_completion_and_skill_install() {
    let invoke = |agent: &str, args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_tag-track"))
            .env("AGENT", agent)
            .args(args)
            .output()
            .unwrap()
    };
    let bash = invoke("0", &["completion", "bash"]);
    assert!(
        bash.status.success(),
        "{}",
        String::from_utf8_lossy(&bash.stderr)
    );
    assert!(bash.stderr.is_empty());
    let script = String::from_utf8(bash.stdout).unwrap();
    assert!(script.contains("complete "));
    assert!(script.contains("skill"));
    assert!(script.contains("install"));
    let agent = invoke("1", &["completion", "bash"]);
    assert!(agent.status.success());
    assert_eq!(agent.stdout, script.as_bytes());

    let install = invoke("0", &["help", "skill", "install"]);
    assert!(install.status.success());
    assert!(String::from_utf8(install.stdout).unwrap().contains("<dir>"));
}

fn fixture_command(dir: &Path) -> Command {
    let mut command = binary();
    command
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("NO_PROXY", "127.0.0.1");
    command
}

#[test]
fn fixture_configuration_errors_are_batch_preflight_failures() {
    let tmp = temp();
    let directory = tmp.path().to_str().unwrap();
    let not_a_directory = tmp.path().join("file");
    std::fs::write(&not_a_directory, b"file").unwrap();
    for (scenario, state, cover, expected) in [
        (Some(""), Some(directory), None, "TAG_TRACK_FIXTURE"),
        (Some("surprise"), Some(directory), None, "TAG_TRACK_FIXTURE"),
        (Some("match"), None, None, "TAG_TRACK_FIXTURE_STATE"),
        (
            Some("match"),
            Some("relative"),
            None,
            "TAG_TRACK_FIXTURE_STATE",
        ),
        (None, Some(directory), None, "TAG_TRACK_FIXTURE_STATE"),
        (
            Some("match"),
            not_a_directory.to_str(),
            None,
            "TAG_TRACK_FIXTURE_STATE",
        ),
        (
            None,
            None,
            Some("http://127.0.0.1:8080/cover.png"),
            "TAG_TRACK_FIXTURE_COVER_URL",
        ),
        (
            Some("match"),
            Some(directory),
            Some("https://example.invalid/cover.png"),
            "TAG_TRACK_FIXTURE_COVER_URL",
        ),
    ] {
        let mut command = fixture_command(tmp.path());
        for (name, value) in [
            ("TAG_TRACK_FIXTURE", scenario),
            ("TAG_TRACK_FIXTURE_STATE", state),
            ("TAG_TRACK_FIXTURE_COVER_URL", cover),
        ] {
            if let Some(value) = value {
                command.env(name, value);
            }
        }
        let output = command
            .args([
                "--json",
                "track",
                "update",
                "--",
                "missing.flac",
                "also-missing.flac",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let results = result["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        for result in results {
            assert!(
                result["error"].as_str().unwrap().contains(expected),
                "{result}"
            );
        }
    }
}

#[test]
fn fixture_artwork_embed_requires_a_writable_state_directory() {
    let tmp = temp();
    let not_a_directory = tmp.path().join("file");
    std::fs::write(&not_a_directory, b"file").unwrap();
    let output = fixture_command(tmp.path())
        .env("TAG_TRACK_FIXTURE", "match")
        .env("TAG_TRACK_FIXTURE_STATE", &not_a_directory)
        .args([
            "--json",
            "artwork",
            "embed",
            "--artwork",
            "missing.png",
            "--",
            "missing.flac",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = result["results"][0]["error"].as_str().unwrap();
    assert!(error.contains("TAG_TRACK_FIXTURE_STATE"), "{error}");
}

#[test]
fn fixture_scenarios_use_the_fingerprint_progress_and_native_write_pipeline() {
    use std::time::{Duration, Instant};

    let tmp = temp();
    let source = tmp.path().join("Wrong Artist - Wrong Title.flac");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anoisesrc=duration=2:seed=37"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let update = |scenario: &str, state: &str, dry_run: bool, input: &Path| {
        let mut command = fixture_command(tmp.path());
        command
            .env("TAG_TRACK_FIXTURE", scenario)
            .env("TAG_TRACK_FIXTURE_STATE", tmp.path().join(state))
            .args([
                "--progress-target",
                "stderr",
                "--json",
                "track",
                "update",
                "--out-dir",
            ])
            .arg(tmp.path().join("tagged"));
        if dry_run {
            command.arg("--dry-run");
        }
        let started = Instant::now();
        let output = command.args(["--"]).arg(input).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let events: Vec<serde_json::Value> = String::from_utf8(output.stderr)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.first().unwrap()["type"], "phase_start");
        assert_eq!(events.last().unwrap()["type"], "complete");
        for pair in events.windows(2) {
            assert!(pair[0]["sequence"].as_u64().unwrap() < pair[1]["sequence"].as_u64().unwrap());
            assert!(pair[0]["percent"].as_f64().unwrap() <= pair[1]["percent"].as_f64().unwrap());
        }
        (result["results"][0].clone(), events, started.elapsed())
    };

    let (matched, events, _) = update("match", "match", false, &source);
    let metadata = &matched["metadata"];
    assert_eq!(metadata["artist"], "Fixture Artist");
    assert_eq!(metadata["title"], "Fixture Track");
    assert_eq!(metadata["album"], "Fixture Album");
    assert_eq!(metadata["genre"], "Electronic");
    assert_eq!(metadata["releaseDate"], "2020-02-03");
    assert_eq!(metadata["source"], "Shazam API");
    assert_eq!(metadata["lookup"], "audio");
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "artwork_downloaded")
    );
    let written = matched["output_file"].as_str().unwrap();
    let inspected = fixture_command(tmp.path())
        .args(["--json", "track", "inspect", "--", written])
        .output()
        .unwrap();
    let result: serde_json::Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let inspection = &result["results"][0]["inspection"];
    assert_eq!(inspection["title"], "Fixture Track");
    assert_eq!(inspection["artist"], "Fixture Artist");
    assert_eq!(inspection["album"], "Fixture Album");
    assert_eq!(inspection["genre"], "Electronic");
    assert_eq!(inspection["date"], "2020-02-03");
    assert_eq!(inspection["artwork_width"], 1400);
    assert_eq!(inspection["artwork_height"], 1400);
    let pixel = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            written,
            "-map",
            "0:v:0",
            "-vf",
            "scale=1:1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-threads",
            "1",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        pixel.status.success(),
        "{}",
        String::from_utf8_lossy(&pixel.stderr)
    );
    assert_eq!(pixel.stdout.len(), 3);
    for (actual, expected) in pixel.stdout.into_iter().zip([37, 99, 191]) {
        assert!(
            actual.abs_diff(expected) <= 4,
            "actual {actual}, expected {expected}"
        );
    }

    let (miss, _, _) = update("no-match", "miss", true, &source);
    assert_eq!(miss["metadata"]["source"], "Filename Fallback");
    assert_eq!(miss["metadata"]["lookup"], "no_match");
    assert_eq!(miss["metadata"]["title"], "Wrong Title");
    assert!(miss["metadata"]["coverArtUrl"].is_null());

    // The progress target owns stderr, so the parsed events hold no warning.
    let (failed, _, _) = update("unavailable", "unavailable", true, &source);
    assert_eq!(failed["metadata"]["source"], "Filename Fallback");
    assert_eq!(failed["metadata"]["lookup"], "failed");

    let (delayed, _, elapsed) = update("delayed", "delay", true, &source);
    assert_eq!(delayed["metadata"]["source"], "Shazam API");
    assert!(elapsed >= Duration::from_secs(2));

    for (state, first) in [("retry", true), ("retry", false), ("fresh-retry", true)] {
        let (retried, _, elapsed) = update("transient-error-then-success", state, true, &source);
        assert_eq!(retried["metadata"]["source"], "Shazam API");
        assert!(tmp.path().join(state).join("shazam-failed-once").is_file());
        if first {
            assert!(elapsed >= Duration::from_millis(400));
        }
    }

    let corrupt = tmp.path().join("No Audio.flac");
    std::fs::write(&corrupt, b"this is not audio").unwrap();
    let (result, _, _) = update("match", "invalid-audio", true, &corrupt);
    assert_eq!(result["metadata"]["source"], "Filename Fallback");
}

#[tokio::test]
async fn external_fixture_cover_url_survives_the_lookup_child() {
    use axum::{Router, http::header, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = temp();
    let source = tmp.path().join("Wrong.flac");
    assert!(
        Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=2"])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let requests = Arc::new(AtomicUsize::new(0));
    let calls = requests.clone();
    let app = Router::new().route(
        "/other-cover.png",
        get(move || async move {
            calls.fetch_add(1, Ordering::Relaxed);
            (
                [(header::CONTENT_TYPE, "image/png")],
                include_bytes!("../src/cli/fixtures/cover.png").as_slice(),
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cover_url = format!("http://{}/other-cover.png", listener.local_addr().unwrap());
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    let mut command = fixture_command(tmp.path());
    command
        .env("TAG_TRACK_FIXTURE", "match")
        .env("TAG_TRACK_FIXTURE_STATE", tmp.path().join("state"))
        .env("TAG_TRACK_FIXTURE_COVER_URL", &cover_url)
        .args(["--json", "track", "update", "--dry-run", "--"])
        .arg(&source);
    let output = tokio::process::Command::from(command)
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["results"][0]["metadata"]["coverArtUrl"], cover_url);
    assert_eq!(requests.load(Ordering::Relaxed), 0);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let cover = client
        .get(&cover_url)
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let cover = image::load_from_memory(&cover).unwrap().into_rgb8();
    assert_eq!(cover.dimensions(), (2, 2));
    assert!(cover.pixels().all(|pixel| pixel.0 == [37, 99, 191]));
    assert_eq!(requests.load(Ordering::Relaxed), 1);
    server.abort();
}
