use crate::{Error, Result};
use clap::{Arg, ArgAction, Command};
use cli_command_kit::{HelpOptions, Mode, Spec, TechInfo};
use std::path::PathBuf;

pub fn help_options() -> HelpOptions {
    let spec = |name: &str, description: &str| Spec {
        name: name.into(),
        description: description.into(),
    };
    HelpOptions {
        skill: Some(
            cli_command_kit::SkillSource::new("alexgorbatchev/tag-track-cli", "main")
                .expect("the fixed skill source names a GitHub repository"),
        ),
        catalog: [(
            "tag-track".into(),
            TechInfo {
                env: vec![
                    spec("AGENT", "1, true, yes select compact output"),
                    spec(
                        "TAG_TRACK_PROGRESS_TARGET",
                        "Progress destination when flags are omitted",
                    ),
                    spec("XDG_CACHE_HOME", "Cache root directory"),
                ],
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    }
}
fn flag(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .help(help)
        .action(ArgAction::SetTrue)
}
/// A value that may be empty or start with a hyphen, such as a track title.
fn value(name: &'static str, placeholder: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .value_name(placeholder)
        .allow_hyphen_values(true)
        .help(help)
}
fn files() -> Arg {
    Arg::new("files")
        .value_name("FILE")
        .num_args(0..)
        .value_parser(clap::value_parser!(PathBuf))
        .help("Audio paths, or - to read newline-delimited paths from stdin")
}
fn destination(command: Command) -> Command {
    command
        .arg(
            value(
                "out-dir",
                "DIRECTORY",
                "Save tagged copies here; default: each source directory",
            )
            .short('o')
            .value_parser(clap::builder::ValueParser::path_buf()),
        )
        .arg(
            flag(
                "in-place",
                "Update files in their own directory and remove a renamed source",
            )
            .short('i'),
        )
}
fn update_options(command: Command) -> Command {
    destination(command.arg(files()))
        .arg(flag(
            "refresh",
            "Fetch fresh metadata and artwork and update cached results",
        ))
        .arg(flag(
            "no-cache",
            "Disable cached metadata and artwork, including for --refresh",
        ))
        .arg(flag(
            "no-lookup",
            "Skip online identification: write only the tags given as flags and keep every other tag, the artwork, the comment and the file name",
        ))
        .arg(flag(
            "dry-run",
            "Preview metadata without modifying audio files",
        ))
        .args(
            [
                ("artist", "Override artist"),
                ("title", "Override track title"),
                ("album", "Override album"),
                (
                    "date",
                    "Override release date: YYYY, YYYY-MM or YYYY-MM-DD",
                ),
                ("genre", "Override genre"),
                (
                    "comment",
                    "Set the user comment; empty clears it, omitted preserves it",
                ),
                ("source-url", "Record this source in provenance"),
            ]
            .map(|(name, help)| value(name, "VALUE", help)),
        )
        .arg(
            value(
                "artwork",
                "IMAGE",
                "Embed artwork from an image path or HTTP(S) URL",
            )
            .alias("cover"),
        )
        .arg(value(
            "progress-target",
            "URI",
            "Stream NDJSON to stdout, stderr, fd://, unix://, or tcp://",
        ))
        .arg(value(
            "progress-socket",
            "PATH",
            "Stream NDJSON to a Unix socket or other progress target",
        ))
}
pub fn command(mode: Mode) -> Result<Command> {
    let root = update_options(
        Command::new("tag-track").about("Inspect, identify, and tag audio without transcoding"),
    )
    .disable_version_flag(true)
    .arg(flag("version", "Print the raw version").global(true))
    .arg(flag("json", "Output structured results as JSON").global(true))
    .arg(
        flag("verbose", "Show detailed progress")
            .short('v')
            .global(true),
    )
    .arg(
        value(
            "job-id",
            "ID",
            "Job ID included in progress events; generated when omitted",
        )
        .global(true),
    )
    .arg(flag("auto-install", "Install missing tools without prompting").global(true))
    .subcommand(
        Command::new("track")
            .about("Inspect and update audio tracks")
            .subcommand(update_options(
                Command::new("update").about("Identify and update tags and cover art"),
            ))
            .subcommand(
                Command::new("inspect")
                    .about("Read existing audio tags and cover dimensions")
                    .arg(files()),
            ),
    )
    .subcommand(
        Command::new("artwork")
            .about("Manage cover art")
            .subcommand(
                destination(
                    Command::new("embed")
                        .about("Embed cover art while preserving existing tags")
                        .arg(files()),
                )
                .arg(value("artwork", "IMAGE", "Image path or HTTP(S) URL").overrides_with("url"))
                .arg(value("url", "URL", "Same as --artwork").overrides_with("artwork"))
                .arg(flag(
                    "prepared-artwork",
                    "Embed a prepared JPEG or PNG at its existing dimensions",
                )),
            ),
    )
    .subcommand(
        Command::new("dependencies")
            .alias("deps")
            .about("Manage required audio tools")
            .subcommand(Command::new("check").about("Verify ffmpeg and ffprobe versions"))
            .subcommand(
                dependency_action("install", "Install named or missing tools")
                    .aliases(["add", "get"]),
            )
            .subcommand(dependency_action("update", "Update named or all tools").alias("upgrade")),
    )
    .subcommand(
        Command::new("self")
            .about("Manage this executable")
            .subcommand(
                Command::new("upgrade")
                    .alias("update")
                    .about("Install the latest published release"),
            ),
    );
    let root = repeatable(root);
    cli_command_kit::setup(root, mode, &help_options()).map_err(|e| Error::Invalid(e.to_string()))
}
/// The last occurrence of a repeated flag wins on every command.
fn repeatable(command: Command) -> Command {
    command.args_override_self(true).mut_subcommands(repeatable)
}
fn dependency_action(name: &'static str, help: &'static str) -> Command {
    Command::new(name).about(help).arg(
        Arg::new("names")
            .value_name("DEPENDENCY")
            .num_args(0..)
            .help("ffmpeg or ffprobe; omitted selects all that apply"),
    )
}
