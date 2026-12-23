mod cache;
mod commands;
mod dependencies;
mod fixtures;
mod output;
use crate::{
    Action, CancellationToken, Error, Options, Result, Workflow, input,
    progress::{EnvelopeReporter, Event},
};
use audio_metadata::{metadata::Resolver, process::Tools};
pub use cache::RunCache;
use clap::{ArgMatches, parser::ValueSource};
use cli_command_kit::{Mode, display_message, display_path};
use cli_event_stream::{Reporter, Target};
pub use commands::{command, help_options};
pub use dependencies::{dependencies, dependency_manager, ensure, release_channel, report_upgrade};
pub use output::{FileResult, Format, Report, print_inspection, print_outcome, write_json};
use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
};

/// A command's flags, which may also be written before the command's name.
struct Flags<'a> {
    selected: &'a ArgMatches,
    root: &'a ArgMatches,
}
impl Flags<'_> {
    fn value<T: Clone + Send + Sync + 'static>(&self, name: &str) -> Option<T> {
        [self.selected, self.root].into_iter().find_map(|matches| {
            let given = matches.try_contains_id(name).is_ok_and(|v| v)
                && matches.value_source(name) == Some(ValueSource::CommandLine);
            given
                .then(|| matches.try_get_one::<T>(name).ok().flatten().cloned())
                .flatten()
        })
    }
    fn text(&self, name: &str) -> Option<String> {
        self.value(name)
    }
    /// A flag for which an empty value means that it was not given.
    fn nonempty(&self, name: &str) -> Option<String> {
        self.text(name).filter(|v| !v.trim().is_empty())
    }
    fn set(&self, name: &str) -> bool {
        self.value(name).unwrap_or(false)
    }
}

fn options(flags: &Flags<'_>, action: Action) -> Options {
    let tags = action != Action::Artwork;
    let tag = |name| flags.text(name).filter(|_| tags);
    Options {
        action,
        out_dir: flags
            .value::<PathBuf>("out-dir")
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| input::expand_home(&p)),
        in_place: flags.set("in-place"),
        dry_run: tags && flags.set("dry-run"),
        artist: tag("artist"),
        title: tag("title"),
        album: tag("album"),
        date: tag("date"),
        genre: tag("genre"),
        comment: tag("comment"),
        source_url: flags.nonempty("source-url").filter(|_| tags),
        prepared_artwork: !tags && flags.set("prepared-artwork"),
        artwork: if tags {
            flags.nonempty("artwork")
        } else {
            flags.nonempty("url").or_else(|| flags.nonempty("artwork"))
        },
    }
}

/// Rejects options no file could be processed with.
fn validate(flags: &Flags<'_>, options: &Options) -> Result<()> {
    if options.action == Action::Artwork && options.artwork.is_none() {
        return Err(Error::Invalid(
            "must specify artwork with --artwork <url|path> or --url <url>".into(),
        ));
    }
    if options.action == Action::Edit && flags.text("source-url").is_some() {
        return Err(Error::Invalid(
            "--source-url records lookup provenance and cannot be combined with --no-lookup".into(),
        ));
    }
    if let Some(date) = &options.date
        && !date.is_empty()
        && !valid_date(date)
    {
        return Err(Error::Invalid(format!(
            "date {date:?} must be YYYY, YYYY-MM or YYYY-MM-DD"
        )));
    }
    Ok(())
}
fn valid_date(date: &str) -> bool {
    let full = match date.len() {
        4 => format!("{date}-01-01"),
        7 => format!("{date}-01"),
        10 => date.to_owned(),
        _ => return false,
    };
    date.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        && chrono::NaiveDate::parse_from_str(&full, "%Y-%m-%d").is_ok()
}

/// `XDG_CACHE_HOME` applies on every platform.
fn cache_root() -> Result<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(dirs::cache_dir)
        .map(|root| root.join("tag-track"))
        .ok_or_else(|| Error::Invalid("cache directory unavailable".into()))
}

fn progress_target(flags: &Flags<'_>) -> Result<Option<Target>> {
    let target = flags
        .nonempty("progress-target")
        .or_else(|| flags.nonempty("progress-socket"))
        .or_else(|| {
            std::env::var("TAG_TRACK_PROGRESS_TARGET")
                .ok()
                .filter(|v| !v.trim().is_empty())
        });
    Ok(target.as_deref().map(Target::parse).transpose()?)
}

pub async fn execute(matches: &ArgMatches, mode: Mode, token: &CancellationToken) -> Result<()> {
    let mut stdout = std::io::stdout();
    if matches.get_flag("version") {
        writeln!(stdout, "{}", env!("CARGO_PKG_VERSION"))?;
        return Ok(());
    }
    let mut root = command(mode)?;
    if cli_command_kit::write_completion(&root, matches, &mut stdout)?
        || cli_command_kit::write_skill(&root, matches, &help_options(), &mut stdout)?
    {
        return Ok(());
    }
    let json = matches.get_flag("json");
    let (action, selected) = match matches.subcommand() {
        None => (Some(Action::Update), matches),
        Some(("dependencies", sub)) => {
            let manager = dependency_manager()?;
            return dependencies(&manager, sub, json, mode, token, &mut stdout).await;
        }
        Some((group, sub)) => match (group, sub.subcommand()) {
            (_, None) => {
                if let Some(group) = root.find_subcommand_mut(group) {
                    group.print_help()?;
                }
                return Ok(());
            }
            ("self", _) => return upgrade(json, mode, token, &mut stdout).await,
            ("artwork", Some((_, sub))) => (Some(Action::Artwork), sub),
            (_, Some(("inspect", sub))) => (None, sub),
            (_, Some((_, sub))) => (Some(Action::Update), sub),
        },
    };
    let flags = Flags {
        selected,
        root: matches,
    };
    let action = match action {
        Some(Action::Update) if flags.set("no-lookup") => Some(Action::Edit),
        action => action,
    };
    let format = if json { Format::Json } else { mode.into() };
    let paths = match input_paths(selected, token).await {
        Ok(paths) if paths.is_empty() && json => {
            let error = Error::Invalid("at least one input file is required".into());
            return fail_all(format, &paths, error, &mut stdout);
        }
        Ok(paths) if paths.is_empty() => {
            let mut shown = &mut root;
            let mut given = matches;
            while let Some((name, sub)) = given.subcommand() {
                shown = shown
                    .find_subcommand_mut(name)
                    .expect("parsed commands are declared");
                given = sub;
            }
            shown.print_help()?;
            return Ok(());
        }
        Ok(paths) => paths,
        Err(error) => return fail_all(format, &[], error, &mut stdout),
    };
    let run = Run {
        flags: &flags,
        paths: &paths,
        format,
        mode,
        token,
    };
    let result = match action {
        Some(action) => run.process(action, &mut stdout).await,
        None => run.inspect(&mut stdout).await,
    };
    match result {
        // A failure before any file was processed is every file's failure.
        Err(Failure::Preflight(error)) => fail_all(format, &paths, error, &mut stdout),
        Err(Failure::Run(error)) => Err(error),
        Ok(()) => Ok(()),
    }
}

async fn upgrade(
    json: bool,
    mode: Mode,
    token: &CancellationToken,
    output: &mut impl Write,
) -> Result<()> {
    let updater = release_channel(
        [
            "TAG_TRACK_RUST_RELEASE_BASE_URL",
            "TAG_TRACK_RUST_RELEASE_OWNER",
            "TAG_TRACK_RUST_RELEASE_REPO",
        ]
        .map(|name| std::env::var(name).ok()),
    )?;
    let current = env!("CARGO_PKG_VERSION");
    if !json && mode == Mode::Human {
        writeln!(
            output,
            "Checking for newer tag-track release (current version: {current})..."
        )?;
    }
    let update = updater.update_running(current, token).await;
    report_upgrade(update, current, json, mode, output)
}

async fn input_paths(selected: &ArgMatches, token: &CancellationToken) -> Result<Vec<PathBuf>> {
    let given: Vec<PathBuf> = selected
        .get_many::<PathBuf>("files")
        .map(|files| files.cloned().collect())
        .unwrap_or_default();
    if given == [PathBuf::from("-")] || given.is_empty() && !std::io::stdin().is_terminal() {
        return input::files_from_lines(&input::read_stdin(token).await?);
    }
    Ok(given
        .iter()
        .filter(|path| !path.as_os_str().is_empty() && path.as_path() != Path::new("-"))
        .map(|path| input::expand_home(path))
        .collect())
}

/// Machine output still reports one result per requested file.
fn fail_all(
    format: Format,
    paths: &[PathBuf],
    error: Error,
    output: &mut impl Write,
) -> Result<()> {
    if format == Format::Json {
        let mut report = Report::new(format);
        let missing = [PathBuf::new()];
        for path in if paths.is_empty() { &missing } else { paths } {
            report.fail(path, "", &error.to_string(), output)?;
        }
        // The caller's error already describes the failure once.
        match report.finish(output) {
            Err(Error::Batch(_)) | Ok(()) => {}
            Err(error) => return Err(error),
        }
    }
    Err(error)
}

enum Failure {
    Preflight(Error),
    Run(Error),
}
fn preflight(error: impl Into<Error>) -> Failure {
    Failure::Preflight(error.into())
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Run(error)
    }
}

/// Whether the rest of a batch is pointless after this error.
fn ends_batch(error: &Error) -> bool {
    crate::exit_code(error) == 130 || matches!(error, Error::Progress(_))
}

struct Run<'a> {
    flags: &'a Flags<'a>,
    paths: &'a [PathBuf],
    format: Format,
    mode: Mode,
    token: &'a CancellationToken,
}
impl Run<'_> {
    fn verbose(&self) -> bool {
        self.flags.root.get_flag("verbose")
    }
    async fn tools(&self) -> std::result::Result<Tools, Failure> {
        let manager = dependency_manager().map_err(preflight)?;
        let mode = if self.format == Format::Json {
            Mode::Agent
        } else {
            self.mode
        };
        let auto = self.flags.root.get_flag("auto-install");
        ensure(&manager, auto, mode, self.token)
            .await
            .map_err(preflight)?;
        let path = manager.child_path(self.token).await.map_err(preflight)?;
        Ok(Tools::new(
            path,
            std::env::current_dir().map_err(preflight)?,
        ))
    }

    async fn inspect(&self, output: &mut impl Write) -> std::result::Result<(), Failure> {
        let tools = self.tools().await?;
        let mut report = Report::new(self.format);
        for path in self.paths {
            match audio_metadata::inspect::inspect(&tools, path, self.token).await {
                Ok(info) => report.inspected(path, info, output)?,
                Err(audio_metadata::Error::Cancelled) => {
                    return Err(Failure::Preflight(audio_metadata::Error::Cancelled.into()));
                }
                Err(error) => report.fail(path, "Inspecting", &error.to_string(), output)?,
            }
        }
        Ok(report.finish(output)?)
    }

    async fn process(
        &self,
        action: Action,
        output: &mut impl Write,
    ) -> std::result::Result<(), Failure> {
        let options = options(self.flags, action);
        validate(self.flags, &options).map_err(preflight)?;
        let fixture = fixtures::Config::from_env().map_err(preflight)?;
        if let Some(fixture) = &fixture
            && let Some(artwork) = &options.artwork
            && !options.dry_run
        {
            fixture.validate_artwork(artwork).map_err(preflight)?;
        }
        let target = progress_target(self.flags).map_err(preflight)?;
        let native = |path: &Path| path.to_str().is_none();
        if target.is_some()
            && (self.paths.iter().any(|path| native(path))
                || options.out_dir.as_deref().is_some_and(native))
        {
            return Err(preflight(Error::Invalid(
                "NDJSON progress requires UTF-8 input/output paths".into(),
            )));
        }
        let tools = self.tools().await?;
        let server = match (&fixture, action) {
            (Some(fixture), Action::Update) => Some(fixture.start().await.map_err(preflight)?),
            _ => None,
        };
        let cache = match &fixture {
            Some(fixture) => RunCache::open(fixture.state_dir.clone(), false, true),
            None => RunCache::open(
                cache_root().map_err(preflight)?,
                self.flags.set("refresh"),
                self.flags.set("no-cache"),
            ),
        };
        let endpoints = server.as_ref().map(|server| server.endpoints.clone());
        const USER_AGENT: &str = concat!(
            "tag-track/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/alexgorbatchev/tag-track-cli)"
        );
        let mut resolver = Resolver::new(
            tools,
            cache.cache(),
            endpoints.unwrap_or_default(),
            USER_AGENT,
        )
        .map_err(preflight)?;
        if fixture.is_some() {
            resolver.http = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .user_agent(USER_AGENT)
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(audio_metadata::Error::from)
                .map_err(preflight)?;
        }
        let reporter = match &target {
            Some(target) => Reporter::connect(target, self.token)
                .await
                .map_err(preflight)?,
            None => Reporter::default(),
        };
        let job = self.flags.root.get_one::<String>("job-id").cloned();
        let reporter = EnvelopeReporter::new(reporter, job.unwrap_or_default());
        let format = match (self.format, &target) {
            (Format::Json, _) => Format::Json,
            (_, Some(Target::Stdout)) => Format::Silent,
            (format, _) => format,
        };
        let batch = Batch {
            run: self,
            workflow: &Workflow { resolver },
            options: &options,
            reporter: &reporter,
            diagnostics: target != Some(Target::Stderr) && format != Format::Silent,
        };
        let result = batch.process(format, output).await;
        // Results of a failed batch are as fresh as those of a successful one.
        if let Err(error) = cache.publish() {
            let error = display_message(&error.to_string());
            writeln!(std::io::stderr(), "WARN: updating the cache: {error}")
                .map_err(Error::from)?;
        }
        Ok(result?)
    }
}

/// One update run after everything that can fail for all files has succeeded.
struct Batch<'a> {
    run: &'a Run<'a>,
    workflow: &'a Workflow,
    options: &'a Options,
    reporter: &'a EnvelopeReporter,
    /// Whether human diagnostics may use standard error.
    diagnostics: bool,
}
impl Batch<'_> {
    async fn process(&self, format: Format, output: &mut impl Write) -> Result<()> {
        let Run {
            paths, mode, token, ..
        } = *self.run;
        let human = format == Format::Human && mode == Mode::Human && self.diagnostics;
        let spinner =
            (human && std::io::stderr().is_terminal() && !self.run.verbose()).then(|| {
                let spinner = indicatif::ProgressBar::new_spinner();
                spinner.set_message(match self.options.action {
                    Action::Update => "Identifying and tagging audio",
                    Action::Edit | Action::Artwork => "Tagging audio",
                });
                spinner.enable_steady_tick(std::time::Duration::from_millis(100));
                spinner
            });
        let verb = match self.options.action {
            Action::Artwork => "Embedding artwork on",
            Action::Update | Action::Edit => "Tagging",
        };
        let mut report = Report::new(format);
        let mut fatal = None;
        for (index, path) in paths.iter().enumerate() {
            let step = index + 1;
            if self.run.verbose() && self.diagnostics {
                writeln!(std::io::stderr(), "Processing: {}", display_path(path))?;
            }
            let processed = self
                .workflow
                .process(path, self.options, self.reporter, step, paths.len(), token)
                .await;
            match processed {
                Ok(outcome) => {
                    if self.diagnostics
                        && let Some(warning) = &outcome.warning
                    {
                        writeln!(std::io::stderr(), "WARN: {}", display_message(warning))?;
                    }
                    if self.run.verbose() && self.diagnostics {
                        writeln!(
                            std::io::stderr(),
                            "Metadata source: {}",
                            display_message(&outcome.metadata.provider)
                        )?;
                    }
                    report.processed(outcome, self.options, output)?;
                }
                Err(error) => {
                    let mut event =
                        Event::new("error", self.reporter.phase().await, step, paths.len());
                    event.error = error.to_string();
                    report.fail(path, verb, &error.to_string(), output)?;
                    if ends_batch(&error) {
                        // Progress consumers need a cancelled run's terminal event too.
                        if !matches!(error, Error::Progress(_)) {
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                self.reporter.emit(event, &CancellationToken::new()),
                            )
                            .await;
                        }
                        for rest in &paths[step..] {
                            report.fail(rest, verb, &error.to_string(), output)?;
                        }
                        fatal = Some(error);
                        break;
                    }
                    if let Err(error) = self.reporter.emit(event, token).await {
                        for rest in &paths[step..] {
                            report.fail(rest, verb, &error.to_string(), output)?;
                        }
                        fatal = Some(error);
                        break;
                    }
                }
            }
        }
        if let Some(spinner) = spinner {
            spinner.finish_and_clear();
        }
        let finished = report.finish(output);
        match fatal {
            Some(error) => Err(error),
            None => finished,
        }
    }
}
