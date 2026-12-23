use crate::{Action, Error, Options, Outcome, Result, identify::Lookup};
use audio_metadata::inspect::Inspection;
use cli_command_kit::{Mode, display_message, display_path};
use serde::Serialize;
use std::{collections::BTreeMap, io::Write, path::Path};

/// How one run reports its results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Human,
    Agent,
    Json,
    /// Progress events own standard output.
    Silent,
}
impl From<Mode> for Format {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Human => Self::Human,
            Mode::Agent => Self::Agent,
        }
    }
}

/// Every file's outcome, in request order.
#[derive(Debug, Serialize)]
pub struct Batch {
    status: &'static str,
    results: Vec<FileResult>,
}
#[derive(Debug, Default, Serialize)]
pub struct FileResult {
    input_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_file: Option<String>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inspection: Option<InspectionResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<MetadataResult>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    dry_run: bool,
}
#[derive(Debug, Serialize)]
struct MetadataResult {
    title: String,
    artist: String,
    album: String,
    genre: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
    #[serde(rename = "releaseDate", skip_serializing_if = "String::is_empty")]
    release_date: String,
    #[serde(rename = "releaseYear")]
    release_year: String,
    #[serde(rename = "coverArtUrl", skip_serializing_if = "String::is_empty")]
    cover_art_url: String,
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    lookup: Option<Lookup>,
    #[serde(rename = "audioSourceUrl", skip_serializing_if = "String::is_empty")]
    audio_source_url: String,
    #[serde(rename = "fetchedAt")]
    fetched_at: String,
}
#[derive(Debug, Serialize)]
struct InspectionResult {
    path: String,
    filename: String,
    format: String,
    codec: String,
    /// Nanoseconds.
    duration: u64,
    duration_seconds: f64,
    bit_rate_kbps: u32,
    sample_rate_hz: u32,
    channels: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    artist: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    album: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    date: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    genre: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    comment: String,
    has_artwork: bool,
    #[serde(skip_serializing_if = "is_zero")]
    artwork_width: u32,
    #[serde(skip_serializing_if = "is_zero")]
    artwork_height: u32,
    is_square_artwork: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    raw_tags: BTreeMap<String, String>,
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl FileResult {
    pub fn failure(path: &Path, error: &str) -> Self {
        Self {
            input_file: text(path),
            status: "error",
            error: Some(error.into()),
            ..Default::default()
        }
    }
    pub fn inspected(path: &Path, info: Inspection) -> Self {
        Self {
            input_file: text(path),
            status: "success",
            inspection: Some(InspectionResult {
                path: text(&info.path),
                filename: info.filename,
                format: info.format,
                codec: info.codec,
                duration: std::time::Duration::try_from_secs_f64(info.duration_seconds)
                    .map(|v| u64::try_from(v.as_nanos()).unwrap_or(u64::MAX))
                    .unwrap_or_default(),
                duration_seconds: info.duration_seconds,
                bit_rate_kbps: info.bit_rate_kbps,
                sample_rate_hz: info.sample_rate_hz,
                channels: info.channels,
                title: info.title,
                artist: info.artist,
                album: info.album,
                date: info.date,
                genre: info.genre,
                comment: info.comment,
                has_artwork: info.has_artwork,
                artwork_width: info.artwork_width,
                artwork_height: info.artwork_height,
                is_square_artwork: info.is_square_artwork,
                raw_tags: info.tags,
            }),
            ..Default::default()
        }
    }
    pub fn processed(outcome: Outcome) -> Self {
        let metadata = outcome.metadata;
        // The zero time marks metadata that was not looked up.
        let fetched_at = if metadata.fetched_at == chrono::DateTime::<chrono::Utc>::default() {
            "0001-01-01T00:00:00Z".into()
        } else {
            metadata
                .fetched_at
                .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
        };
        Self {
            input_file: text(&outcome.source),
            output_file: (!outcome.dry_run).then(|| text(&outcome.path)),
            status: "success",
            metadata: Some(MetadataResult {
                release_year: metadata.release_year(),
                title: metadata.title,
                artist: metadata.artist,
                album: metadata.album,
                genre: metadata.genre,
                comment: outcome.comment,
                release_date: metadata.release_date,
                cover_art_url: metadata.cover_url,
                source: metadata.provider,
                lookup: outcome.lookup,
                audio_source_url: metadata.audio_source_url,
                fetched_at,
            }),
            dry_run: outcome.dry_run,
            ..Default::default()
        }
    }
}

/// Collects file results: prints each as text, or all of them as one JSON batch.
pub struct Report {
    format: Format,
    results: Vec<FileResult>,
    errors: Vec<String>,
}
impl Report {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            results: Vec::new(),
            errors: Vec::new(),
        }
    }
    /// Records one file's failure; `verb` names the work, such as "Tagging".
    pub fn fail(
        &mut self,
        path: &Path,
        verb: &str,
        error: &str,
        output: &mut impl Write,
    ) -> Result<()> {
        let shown = display_path(path);
        self.errors.push(if path.as_os_str().is_empty() {
            error.into()
        } else {
            format!("{shown}: {error}")
        });
        let error_text = display_message(error);
        match self.format {
            Format::Json => self.results.push(FileResult::failure(path, error)),
            Format::Agent => writeln!(output, "file: {shown}\nstatus: error\nerror: {error_text}")?,
            Format::Human => writeln!(output, "[ERROR] {verb} {shown}: {error_text}")?,
            Format::Silent => {}
        }
        Ok(())
    }
    pub fn inspected(
        &mut self,
        path: &Path,
        info: Inspection,
        output: &mut impl Write,
    ) -> Result<()> {
        match self.format {
            Format::Json => self.results.push(FileResult::inspected(path, info)),
            Format::Agent => print_inspection(&info, Mode::Agent, output)?,
            Format::Human => print_inspection(&info, Mode::Human, output)?,
            Format::Silent => {}
        }
        Ok(())
    }
    pub fn processed(
        &mut self,
        outcome: Outcome,
        options: &Options,
        output: &mut impl Write,
    ) -> Result<()> {
        match self.format {
            Format::Json => self.results.push(FileResult::processed(outcome)),
            Format::Agent => print_outcome(&outcome, options, Mode::Agent, output)?,
            Format::Human => print_outcome(&outcome, options, Mode::Human, output)?,
            Format::Silent => {}
        }
        Ok(())
    }
    /// Prints the JSON batch, then fails when any file failed.
    pub fn finish(self, output: &mut impl Write) -> Result<()> {
        if self.format == Format::Json {
            write_json(
                &Batch {
                    status: if self.errors.is_empty() {
                        "success"
                    } else {
                        "error"
                    },
                    results: self.results,
                },
                output,
            )?;
        }
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Batch(self.errors.join("; ")))
        }
    }
}

pub fn write_json(value: &impl Serialize, output: &mut impl Write) -> Result<()> {
    serde_json::to_writer(&mut *output, value).map_err(std::io::Error::from)?;
    Ok(writeln!(output)?)
}

pub fn print_outcome(
    outcome: &Outcome,
    options: &Options,
    mode: Mode,
    output: &mut impl Write,
) -> Result<()> {
    let metadata = &outcome.metadata;
    let (source, path) = (display_path(&outcome.source), display_path(&outcome.path));
    let mut lines = Vec::new();
    let field = |name: &str, value: &str| format!("{name}{}", display_message(value));
    let optional = |lines: &mut Vec<String>, name: &str, value: &str| {
        if !value.is_empty() {
            lines.push(field(name, value));
        }
    };
    let year = metadata.release_year();
    match (mode, options.action, outcome.dry_run) {
        (Mode::Agent, Action::Artwork, _) => lines.extend([
            format!("file: {source}"),
            field("artwork: ", &metadata.cover_url),
            "status: ok".into(),
            format!("output: {path}"),
        ]),
        (Mode::Human, Action::Artwork, _) => {
            lines.push(format!("[OK] Artwork embedded: {path}"));
        }
        (Mode::Agent, _, true) => lines.extend([
            format!("file: {source}"),
            field("title: ", &metadata.title),
            field("artist: ", &metadata.artist),
            field("album: ", &metadata.album),
            field("year: ", &year),
            field("source: ", &metadata.provider),
            field("cover_art: ", &metadata.cover_url),
            "dry_run: true".into(),
        ]),
        (Mode::Human, _, true) => {
            lines.extend([
                format!("Preview for {source}:"),
                field("  Artist: ", &metadata.artist),
                field("  Title: ", &metadata.title),
            ]);
            optional(&mut lines, "  Album: ", &metadata.album);
            optional(&mut lines, "  Year: ", &year);
            optional(&mut lines, "  Artwork: ", &metadata.cover_url);
            lines.extend([
                field("  Source: ", &metadata.provider),
                "  [DRY RUN - file was not modified]\n".into(),
            ]);
        }
        (Mode::Agent, _, false) => {
            lines.extend([
                format!("file: {source}"),
                field("title: ", &metadata.title),
                field("artist: ", &metadata.artist),
            ]);
            optional(&mut lines, "album: ", &metadata.album);
            optional(&mut lines, "year: ", &year);
            lines.extend([
                field("source: ", &metadata.provider),
                format!("output: {path}"),
            ]);
        }
        (Mode::Human, action, false) => {
            if action == Action::Edit {
                let edited = options.edited();
                lines.push(format!(
                    "  - edited: {}",
                    if edited.is_empty() {
                        "no tags".into()
                    } else {
                        edited.join(", ")
                    }
                ));
            } else if !metadata.title.is_empty() {
                lines.extend([
                    display_message(&format!(
                        "  - matched: \"{} - {}\" ({}, {year})",
                        metadata.artist, metadata.title, metadata.album
                    )),
                    field("  - source: ", &metadata.provider),
                ]);
            }
            lines.push(format!("DONE: {path}"));
        }
    }
    Ok(writeln!(output, "{}", lines.join("\n"))?)
}

/// Whole seconds in the `1h2m3s` form.
fn duration(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{rest}s"),
        (0, _) => format!("{minutes}m{rest}s"),
        _ => format!("{hours}h{minutes}m{rest}s"),
    }
}

pub fn print_inspection(info: &Inspection, mode: Mode, output: &mut impl Write) -> Result<()> {
    let path = display_path(&info.path);
    let length = duration(info.duration_seconds);
    let names = if mode == Mode::Agent {
        writeln!(
            output,
            "file: {path}\nformat: {}\ncodec: {}\nduration: {length}\nbitrate: {} kbps\nsample_rate: {} Hz\nchannels: {}",
            info.format, info.codec, info.bit_rate_kbps, info.sample_rate_hz, info.channels
        )?;
        ["title", "artist", "album", "date", "genre", "comment"]
    } else {
        writeln!(
            output,
            "File: {path}\n  Codec / Format: {} ({}, {} kbps, {} Hz)\n  Duration: {length}",
            info.codec, info.format, info.bit_rate_kbps, info.sample_rate_hz
        )?;
        [
            "  Title",
            "  Artist",
            "  Album",
            "  Date / Year",
            "  Genre",
            "  Comment",
        ]
    };
    for (name, value) in names.into_iter().zip([
        &info.title,
        &info.artist,
        &info.album,
        &info.date,
        &info.genre,
        &info.comment,
    ]) {
        if !value.is_empty() {
            writeln!(output, "{name}: {}", display_message(value))?;
        }
    }
    let size = format!("{}x{}", info.artwork_width, info.artwork_height);
    if mode == Mode::Agent {
        writeln!(output, "has_artwork: {}", info.has_artwork)?;
        if info.has_artwork {
            writeln!(
                output,
                "artwork_dimensions: {size}\nartwork_square: {}",
                info.is_square_artwork
            )?;
        }
    } else {
        let note = if info.is_square_artwork {
            " (1:1 square)"
        } else {
            ""
        };
        if info.has_artwork {
            writeln!(output, "  Cover Art: {size}{note}\n")?;
        } else {
            writeln!(output, "  Cover Art: none\n")?;
        }
    }
    Ok(())
}
