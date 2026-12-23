use crate::{
    CancellationToken, Error, Result,
    identify::{Hint, Identity, Lookup, identify},
    input,
    progress::{EnvelopeReporter, Event, MetadataInfo, ResultInfo},
};
use audio_metadata::{
    inspect::inspect,
    metadata::{Metadata, Resolver},
    tag::{self, TagUpdate},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

pub const EXISTING_TAGS: &str = "Existing tags";
const DIRECT_ARTWORK: &str = "Direct Artwork";
const MAX_ARTWORK: usize = 20 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    /// Identify the recording and write everything known about it.
    #[default]
    Update,
    /// Write only the supplied tags, without a lookup.
    Edit,
    /// Replace the cover and keep every tag.
    Artwork,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub action: Action,
    pub out_dir: Option<PathBuf>,
    pub in_place: bool,
    pub dry_run: bool,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
    pub comment: Option<String>,
    pub source_url: Option<String>,
    pub artwork: Option<String>,
    pub prepared_artwork: bool,
}
impl Options {
    /// The tags an edit writes, as reported to people.
    pub fn edited(&self) -> Vec<&'static str> {
        [
            ("title", self.title.is_some()),
            ("artist", self.artist.is_some()),
            ("album", self.album.is_some()),
            ("date", self.date.is_some()),
            ("genre", self.genre.is_some()),
            ("comment", self.comment.is_some()),
            ("artwork", self.artwork.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, edited)| edited.then_some(name))
        .collect()
    }
}
#[derive(Debug)]
pub struct Outcome {
    pub source: PathBuf,
    /// The written file, or where a dry run would write it.
    pub path: PathBuf,
    pub metadata: Metadata,
    /// How the online lookup ended, when there was one.
    pub lookup: Option<Lookup>,
    /// The comment supplied or kept; a generated one is not reported.
    pub comment: Option<String>,
    pub dry_run: bool,
    /// Why the lookup or the provider's cover is missing.
    pub warning: Option<String>,
}
pub struct Workflow {
    pub resolver: Resolver,
}

fn target_path(source: &Path, metadata: &Metadata, options: &Options) -> Result<PathBuf> {
    let directory = if options.in_place {
        None
    } else {
        options.out_dir.as_deref()
    };
    let directory = directory.unwrap_or_else(|| source.parent().unwrap_or(Path::new(".")));
    let extension = source
        .extension()
        .ok_or_else(|| Error::Invalid("audio file has no extension".into()))?;
    if options.action == Action::Edit {
        return Ok(directory.join(source.file_name().unwrap_or_default()));
    }
    let mut filename = if metadata.artist.is_empty() {
        let stem = source.file_stem().unwrap_or_default();
        stem.to_str().map_or_else(
            || stem.to_owned(),
            |name| OsString::from(input::search_name(name)),
        )
    } else {
        input::search_name(&format!("{} - {}", metadata.artist, metadata.title)).into()
    };
    filename.push(".");
    filename.push(
        extension
            .to_str()
            .map_or_else(|| extension.to_owned(), |v| v.to_lowercase().into()),
    );
    Ok(directory.join(filename))
}

/// A comment without the provenance this CLI or fetch-track generated.
pub fn user_comment(comment: &str) -> &str {
    static PROVENANCE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^Source: .* \| Metadata: .* \| (?:Tagged|Fetched): [0-9]{4}-[0-9]{2}-[0-9]{2}$",
        )
        .expect("valid provenance pattern")
    });
    const JOINER: &str = " | ";
    if let Some(index) = comment.rfind(" | Source: ")
        && PROVENANCE.is_match(&comment[index + JOINER.len()..])
    {
        return &comment[..index];
    }
    if PROVENANCE.is_match(comment) {
        return "";
    }
    comment
}

impl Workflow {
    /// Encode a cover as a square JPEG or pass a prepared image to the native tag writer.
    async fn cover(
        &self,
        location: &str,
        prepared: bool,
        token: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let bytes = if location.starts_with("http://") || location.starts_with("https://") {
            self.resolver.artwork(location, token).await?
        } else {
            use std::io::Read;
            let file = std::fs::File::open(input::expand_home(Path::new(location)))
                .map_err(|e| Error::Invalid(format!("reading artwork file {location}: {e}")))?;
            let mut bytes = Vec::new();
            file.take(MAX_ARTWORK as u64 + 1).read_to_end(&mut bytes)?;
            if bytes.len() > MAX_ARTWORK {
                return Err(Error::Invalid("artwork exceeds 20 MiB".into()));
            }
            bytes
        };
        if prepared {
            audio_metadata::check_cancel(token)?;
            if bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Ok(bytes);
            }
            return Err(Error::Invalid(
                "prepared artwork must be a JPEG or PNG".into(),
            ));
        }
        let blocking = |bytes: Vec<u8>| async move {
            tokio::task::spawn_blocking(move || audio_metadata::tag::square_art(&bytes))
                .await
                .map_err(|e| Error::Invalid(format!("artwork worker: {e}")))
        };
        let error = match blocking(bytes.clone()).await? {
            Ok(cover) => return Ok(cover),
            Err(error) => error,
        };
        let mut image = tempfile::NamedTempFile::new()?;
        std::io::Write::write_all(&mut image, &bytes)?;
        let arguments: Vec<OsString> = ["-v", "error", "-nostdin", "-i"]
            .into_iter()
            .map(OsString::from)
            .chain([image.path().as_os_str().to_owned()])
            .chain(
                [
                    "-frames:v",
                    "1",
                    "-f",
                    "image2pipe",
                    "-c:v",
                    "png",
                    "pipe:1",
                ]
                .map(Into::into),
            )
            .collect();
        match self
            .resolver
            .tools
            .run(
                "ffmpeg",
                &arguments,
                256 * 1024 * 1024,
                Duration::from_secs(30),
                token,
            )
            .await
        {
            Ok(decoded) => Ok(blocking(decoded).await??),
            Err(audio_metadata::Error::Cancelled) => Err(audio_metadata::Error::Cancelled.into()),
            Err(_) => Err(error.into()),
        }
    }

    pub async fn process(
        &self,
        source: &Path,
        options: &Options,
        reporter: &EnvelopeReporter,
        step: usize,
        total: usize,
        token: &CancellationToken,
    ) -> Result<Outcome> {
        audio_metadata::check_cancel(token)?;
        if !std::fs::metadata(source).is_ok_and(|v| v.is_file()) {
            return Err(Error::Invalid("file not found or is directory".into()));
        }
        let mut event = Event::new("phase_start", "identify", step, total);
        let name = source.file_name().unwrap_or_default().to_string_lossy();
        event.message = match options.action {
            Action::Update => format!("identifying track metadata for {name}"),
            Action::Edit | Action::Artwork => format!("reading existing tags for {name}"),
        };
        reporter.emit(event, token).await?;
        let mut comment = None;
        let mut lookup = None;
        let mut metadata = match options.action {
            Action::Update => {
                let identity = self.lookup(source, options, token).await?;
                lookup = Some(identity.lookup);
                identity.metadata
            }
            Action::Edit | Action::Artwork => {
                let existing = inspect(&self.resolver.tools, source, token).await.map_err(
                    |error| match error {
                        audio_metadata::Error::Cancelled => Error::Audio(error),
                        error => Error::Invalid(format!("reading existing tags: {error}")),
                    },
                )?;
                comment = Some(existing.comment);
                Metadata {
                    title: existing.title,
                    artist: existing.artist,
                    album: existing.album,
                    genre: existing.genre,
                    release_date: existing.date,
                    provider: if options.action == Action::Edit {
                        EXISTING_TAGS
                    } else {
                        DIRECT_ARTWORK
                    }
                    .into(),
                    ..Default::default()
                }
            }
        };
        for (target, override_value) in [
            (&mut metadata.artist, &options.artist),
            (&mut metadata.title, &options.title),
            (&mut metadata.album, &options.album),
            (&mut metadata.genre, &options.genre),
            (&mut metadata.release_date, &options.date),
            (&mut metadata.cover_url, &options.artwork),
            (&mut metadata.audio_source_url, &options.source_url),
        ] {
            if let Some(value) = override_value {
                target.clone_from(value);
            }
        }
        if options.comment.is_some() {
            comment.clone_from(&options.comment);
        }
        if options.action == Action::Update {
            metadata.fetched_at = chrono::Utc::now();
        }
        let mut event = Event::new("metadata_found", "identify", step, total);
        event.metadata = Some(MetadataInfo::from(&metadata));
        reporter.emit(event, token).await?;
        let target = target_path(source, &metadata, options)?;
        let mut warning = (lookup == Some(Lookup::Failed)).then(|| {
            format!("a metadata service could not answer for {name}; its file name was used")
        });
        if !options.dry_run {
            let artwork = if metadata.cover_url.is_empty() {
                None
            } else {
                match self
                    .cover(&metadata.cover_url, options.prepared_artwork, token)
                    .await
                {
                    Ok(cover) => {
                        reporter
                            .emit(
                                Event::new("artwork_downloaded", "artwork", step, total),
                                token,
                            )
                            .await?;
                        Some(cover)
                    }
                    // A provider's cover is optional; a requested one is not.
                    Err(error) if options.artwork.is_none() && crate::exit_code(&error) != 130 => {
                        warning = Some(format!("cover {}: {error}", metadata.cover_url));
                        None
                    }
                    Err(error) => return Err(error),
                }
            };
            let edits = self
                .edits(source, &metadata, options, artwork, token)
                .await?;
            self.write(source, &target, edits, options, token).await?;
            reporter
                .emit(Event::new("tagged", "tag", step, total), token)
                .await?;
        }
        let mut event = Event::new("complete", "complete", step, total);
        if options.dry_run {
            event.message = "metadata preview complete".into();
        }
        event.result = Some(ResultInfo {
            path: target.clone(),
            title: metadata.title.clone(),
            artist: metadata.artist.clone(),
            album: metadata.album.clone(),
            release_year: metadata.release_year(),
            source: metadata.provider.clone(),
            status: if options.dry_run { "dry_run" } else { "ok" },
        });
        reporter.emit(event, token).await?;
        Ok(Outcome {
            source: source.to_owned(),
            path: target,
            metadata,
            lookup,
            comment,
            dry_run: options.dry_run,
            warning,
        })
    }

    async fn lookup(
        &self,
        source: &Path,
        options: &Options,
        token: &CancellationToken,
    ) -> Result<Identity> {
        let name = source.file_stem().and_then(|v| v.to_str()).ok_or_else(|| {
            Error::Invalid(
                "track search requires a UTF-8 filename; use --no-lookup or artwork embed for native paths"
                    .into(),
            )
        })?;
        let query = input::search_name(name);
        let (artist, title) = query.split_once(" - ").unwrap_or(("", &query));
        fn given(value: &Option<String>) -> Option<&str> {
            value.as_deref().filter(|v| !v.is_empty())
        }
        let hint = Hint {
            query: &query,
            artist: given(&options.artist).unwrap_or(artist),
            title: given(&options.title).unwrap_or(title),
        };
        identify(&self.resolver, source, &hint, token).await
    }

    /// The fields this write changes. An identified update keeps the tags its
    /// providers did not know.
    async fn edits(
        &self,
        source: &Path,
        metadata: &Metadata,
        options: &Options,
        artwork: Option<Vec<u8>>,
        token: &CancellationToken,
    ) -> Result<TagUpdate> {
        match options.action {
            Action::Artwork => Ok(TagUpdate {
                artwork,
                ..Default::default()
            }),
            Action::Edit => Ok(TagUpdate {
                title: options.title.clone(),
                artist: options.artist.clone(),
                album: options.album.clone(),
                genre: options.genre.clone(),
                date: options.date.clone(),
                comment: options.comment.clone(),
                artwork,
            }),
            Action::Update => {
                let comment = match &options.comment {
                    Some(comment) => comment.clone(),
                    None => {
                        let existing = inspect(&self.resolver.tools, source, token).await?;
                        let provenance = format!(
                            "Source: {} | Metadata: {} | Tagged: {}",
                            if metadata.audio_source_url.is_empty() {
                                "local file"
                            } else {
                                &metadata.audio_source_url
                            },
                            metadata.provider,
                            metadata.fetched_at.format("%Y-%m-%d")
                        );
                        match user_comment(&existing.comment) {
                            "" => provenance,
                            comment => format!("{comment} | {provenance}"),
                        }
                    }
                };
                let known = |value: &str, given: &Option<String>| {
                    (given.is_some() || !value.is_empty()).then(|| value.to_owned())
                };
                Ok(TagUpdate {
                    title: known(&metadata.title, &options.title),
                    artist: known(&metadata.artist, &options.artist),
                    album: known(&metadata.album, &options.album),
                    genre: known(&metadata.genre, &options.genre),
                    date: known(&metadata.release_date, &options.date),
                    comment: Some(comment),
                    artwork,
                })
            }
        }
    }

    async fn write(
        &self,
        source: &Path,
        target: &Path,
        edits: TagUpdate,
        options: &Options,
        token: &CancellationToken,
    ) -> Result<()> {
        let (input, output, cancellation) = (source.to_owned(), target.to_owned(), token.clone());
        tokio::task::spawn_blocking(move || tag::write(&input, &output, &edits, &cancellation))
            .await
            .map_err(|e| Error::Invalid(format!("audio tag worker: {e}")))??;
        if options.in_place && std::fs::canonicalize(source)? != std::fs::canonicalize(target)? {
            std::fs::remove_file(source).map_err(|e| {
                Error::Invalid(format!(
                    "tagged output retained at {}, but source removal failed: {e}",
                    target.display()
                ))
            })?;
        }
        Ok(())
    }
}
