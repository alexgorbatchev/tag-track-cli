use super::output::write_json;
use crate::{CancellationToken, Error, Result};
use clap::ArgMatches;
use cli_command_kit::{Mode, display_message};
use cli_deps::DependencyReport;
use serde::Serialize;
use std::{
    io::{IsTerminal, Write},
    sync::{Arc, LazyLock},
};

const RELEASE_BASE_URL: &str = "https://github.com";
const RELEASE_OWNER: &str = "alexgorbatchev";
const RELEASE_REPO: &str = "tag-track-cli";

pub fn dependency_manager() -> Result<cli_deps::Manager> {
    let bin = cli_deps::managed_bin_dir("tag-track")?;
    let runner = Arc::new(cli_deps::ProcessRunner {
        path: Some(cli_deps::managed_path(
            &bin,
            std::env::var_os("PATH").as_deref(),
        )?),
        ..Default::default()
    });
    let installer = Arc::new(cli_deps::PackageInstaller {
        package: "ffmpeg".into(),
        runner: runner.clone(),
    });
    let mut dependencies = Vec::new();
    for name in ["ffmpeg", "ffprobe"] {
        let mut dependency = cli_deps::Dependency::new(name, "4.4");
        dependency.version_args = vec!["-version".into()];
        dependency.install_url = "https://ffmpeg.org/download.html".into();
        dependency.installer = Some(installer.clone());
        dependency.parse_version = Some(Arc::new(|_, banner| ffmpeg_version(banner)));
        dependencies.push(dependency);
    }
    Ok(cli_deps::Manager::new(cli_deps::Config {
        app_name: "tag-track".into(),
        dependencies,
        runner: Some(runner),
        // Selecting the child PATH verifies versions again within the same run.
        cache: Some(Arc::new(cli_deps::MemoryCache::default())),
        ..Default::default()
    })?)
}
/// The numeric version of a release or snapshot build, such as `7.1.1-1ubuntu1`.
fn ffmpeg_version(banner: &str) -> String {
    static VERSION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^ff(?:mpeg|probe)\s+version\s+(?:n|N-)?([0-9]+(?:\.[0-9]+)*(?:-[a-zA-Z0-9.+]+)?)",
        )
        .expect("valid version pattern")
    });
    let line = banner.trim().lines().next().unwrap_or_default().trim();
    VERSION.captures(line).map_or_else(
        || cli_deps::default_version_parser("ffmpeg", &banner.replacen("ffprobe", "ffmpeg", 1)),
        |found| found[1].to_owned(),
    )
}
pub async fn ensure(
    manager: &cli_deps::Manager,
    auto: bool,
    mode: Mode,
    token: &CancellationToken,
) -> Result<()> {
    let reports = manager.verify(token).await?;
    let failed: Vec<_> = reports
        .iter()
        .filter(|r| !r.satisfied)
        .map(DependencyReport::summary)
        .collect();
    if failed.is_empty() {
        return Ok(());
    }
    let failed = failed.join(", ");
    let accepted = auto
        || mode == Mode::Human
            && std::io::stdin().is_terminal()
            && dialoguer::Confirm::new()
                .with_prompt(format!(
                    "Missing required dependencies: {failed}. Install them?"
                ))
                .default(true)
                .interact()
                .map_err(|e| Error::Invalid(e.to_string()))?;
    if accepted {
        manager.install_unsatisfied(token).await?.into_result()?;
        if manager
            .verify(token)
            .await?
            .iter()
            .all(|report| report.satisfied)
        {
            return Ok(());
        }
        return Err(Error::Invalid(
            "audio tools remain unavailable or outdated after installation".into(),
        ));
    }
    Err(Error::Invalid(format!(
        "required dependencies: {failed}. Run tag-track dependencies install or pass --auto-install"
    )))
}

/// Releases come from GitHub unless all three values name another channel.
pub fn release_channel(values: [Option<String>; 3]) -> Result<cli_deps::Updater> {
    let (base, owner, repo) = match values {
        [None, None, None] => (
            RELEASE_BASE_URL.into(),
            RELEASE_OWNER.into(),
            RELEASE_REPO.into(),
        ),
        [Some(base), Some(owner), Some(repo)] => (base, owner, repo),
        _ => return Err(Error::Invalid("set TAG_TRACK_RUST_RELEASE_BASE_URL, TAG_TRACK_RUST_RELEASE_OWNER, and TAG_TRACK_RUST_RELEASE_REPO together".into())),
    };
    Ok(cli_deps::Updater {
        channel: Some(cli_deps::ReleaseChannel::new(&base, owner, repo)?),
    })
}

#[derive(Serialize)]
struct UpgradeResult<'a> {
    status: &'a str,
    version: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    error: &'a str,
}

/// Reports a finished update; the caller owns the network and the executable.
pub fn report_upgrade(
    update: cli_deps::Result<cli_deps::Update>,
    current: &str,
    json: bool,
    mode: Mode,
    output: &mut impl Write,
) -> Result<()> {
    let (status, version) = match &update {
        Ok(cli_deps::Update::Current(_)) => ("current", current),
        Ok(cli_deps::Update::Installed(version)) => ("ok", version.as_str()),
        Err(_) => ("error", current),
    };
    if json {
        let error = update.as_ref().err().map(ToString::to_string);
        write_json(
            &UpgradeResult {
                status,
                version,
                error: error.as_deref().unwrap_or_default(),
            },
            output,
        )?;
    } else if update.is_ok() {
        match (mode, status) {
            (Mode::Agent, _) => writeln!(output, "upgrade: {status}\nversion: {version}")?,
            (Mode::Human, "current") => {
                writeln!(
                    output,
                    "tag-track is already up to date (version {version})."
                )?;
            }
            (Mode::Human, _) => {
                writeln!(
                    output,
                    "Successfully upgraded tag-track to version {version}!"
                )?;
            }
        }
    }
    update?;
    Ok(())
}

#[derive(Serialize)]
struct DependencyResult {
    status: &'static str,
    dependencies: Vec<DependencyReport>,
    changed: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    error: String,
}

pub async fn dependencies(
    manager: &cli_deps::Manager,
    matches: &ArgMatches,
    json: bool,
    mode: Mode,
    token: &CancellationToken,
    output: &mut impl Write,
) -> Result<()> {
    let action = matches.subcommand().filter(|(verb, _)| *verb != "check");
    let mut changed = Vec::new();
    let mut failure: Option<Error> = None;
    if let Some((verb, args)) = action {
        match change(manager, verb, args, &mut changed, token).await {
            Ok(()) => {}
            Err(error) if crate::exit_code(&error) == 130 => return Err(error),
            Err(error) => failure = Some(error),
        }
        if !json {
            if let Some(error) = failure {
                return Err(error);
            }
            let done = if verb == "install" {
                "installed"
            } else {
                "updated"
            };
            if changed.is_empty() {
                writeln!(output, "All dependencies are already satisfied.")?;
            } else {
                writeln!(output, "Successfully {done}: {}", changed.join(", "))?;
            }
            return Ok(());
        }
    }
    let reports = manager.verify(token).await?;
    let failure = failure.or_else(|| {
        let failed: Vec<_> = reports
            .iter()
            .filter(|r| !r.satisfied)
            .map(DependencyReport::summary)
            .collect();
        (!failed.is_empty())
            .then(|| Error::Invalid(format!("required dependencies: {}", failed.join(", "))))
    });
    if json {
        write_json(
            &DependencyResult {
                status: if failure.is_some() { "error" } else { "ok" },
                dependencies: reports,
                changed,
                error: failure
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
            },
            output,
        )?;
        return failure.map_or(Ok(()), Err);
    }
    for report in &reports {
        print_report(report, mode, output)?;
    }
    if mode == Mode::Agent {
        match &failure {
            None => writeln!(output, "status: ok")?,
            Some(error) => writeln!(
                output,
                "status: error\nerror: {}",
                display_message(&error.to_string())
            )?,
        }
    } else if failure.is_none() {
        writeln!(output, "\nAll dependencies met.")?;
    }
    failure.map_or(Ok(()), Err)
}

async fn change(
    manager: &cli_deps::Manager,
    verb: &str,
    args: &ArgMatches,
    changed: &mut Vec<String>,
    token: &CancellationToken,
) -> Result<()> {
    let install = verb == "install";
    let names: Vec<String> = args
        .get_many("names")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if names.is_empty() {
        let outcome = if install {
            manager.install_unsatisfied(token).await?
        } else {
            manager.update_all(token).await?
        };
        changed.extend(outcome.completed.iter().cloned());
        if !outcome.is_success() {
            return Err(batch_error(
                outcome.failures.into_iter().map(|f| (f.name, f.error)),
                verb,
            ));
        }
        return Ok(());
    }
    let mut failures = Vec::new();
    for name in names {
        let result = if install {
            manager.install(&name, token).await
        } else {
            manager.update(&name, token).await
        };
        match result {
            Ok(()) => changed.push(name),
            Err(cli_deps::Error::Cancelled) => return Err(cli_deps::Error::Cancelled.into()),
            Err(error) => failures.push((name, error)),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(batch_error(failures.into_iter(), verb))
    }
}
fn batch_error(failures: impl Iterator<Item = (String, cli_deps::Error)>, verb: &str) -> Error {
    let failures: Vec<_> = failures
        .map(|(name, error)| format!("{verb} {name}: {error}"))
        .collect();
    Error::Invalid(failures.join("; "))
}

fn print_report(report: &DependencyReport, mode: Mode, output: &mut impl Write) -> Result<()> {
    let DependencyReport {
        name,
        min_version,
        detected_version,
        ..
    } = report;
    let error = display_message(&report.error);
    match (mode, report.satisfied, report.installed) {
        (Mode::Agent, true, _) => writeln!(
            output,
            "{name}: ok (version {detected_version}, min {min_version})"
        ),
        (Mode::Agent, _, false) => writeln!(output, "{name}: missing"),
        (Mode::Agent, _, true) => writeln!(
            output,
            "{name}: fail (version {detected_version}, min {min_version})"
        ),
        (Mode::Human, true, _) => {
            writeln!(
                output,
                "{name}: {detected_version} (min {min_version}) [OK]"
            )
        }
        (Mode::Human, _, false) => {
            writeln!(output, "{name}: missing in $PATH [FAIL] - {error}")
        }
        (Mode::Human, _, true) => writeln!(
            output,
            "{name}: {detected_version} (min {min_version}) [FAIL] - {error}"
        ),
    }?;
    Ok(())
}
