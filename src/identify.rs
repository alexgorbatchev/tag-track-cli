//! Identification policy: audio recognition first, then artist-checked text
//! searches, then the file name.
use crate::{CancellationToken, Result};
use audio_metadata::{
    cache::Cache,
    identity::normalize,
    metadata::{Metadata, Resolver},
};
use std::{path::Path, time::Duration};

pub const FILENAME_FALLBACK: &str = "Filename Fallback";
const CACHED: &str = " [cached]";
const METADATA_TTL: Duration = Duration::from_secs(7 * 86400);

/// What the file name or the caller says the recording is.
pub struct Hint<'a> {
    pub query: &'a str,
    pub artist: &'a str,
    pub title: &'a str,
}

/// Returns the cached, recognized or found identity, or the hint itself.
///
/// Recognized audio wins over the hint, because tagging a misnamed file is the
/// point. A fallback is not cached, so a later run can still identify the file.
pub async fn identify(
    resolver: &Resolver,
    path: &Path,
    hint: &Hint<'_>,
    token: &CancellationToken,
) -> Result<Metadata> {
    audio_metadata::check_cancel(token)?;
    let key = format!(
        "{}:{}:{}:{}",
        Cache::file_key(path)?,
        hint.query,
        hint.artist,
        hint.title
    );
    if let Ok(Some(mut hit)) = resolver.cache.get::<Metadata>("metadata", &key) {
        if !hit.provider.ends_with(CACHED) {
            hit.provider.push_str(CACHED);
        }
        return Ok(hit);
    }
    let recognized = resolver
        .identify(path, token, |found| {
            !found.title.is_empty() && !found.artist.is_empty()
        })
        .await?;
    let found = match recognized {
        Some(found) => Some(complete(resolver, found, token).await?),
        None => {
            let mut query = hint.query.replace('_', " ");
            if !query.to_lowercase().contains(&hint.artist.to_lowercase()) {
                query = format!("{} {query}", hint.artist);
            }
            search(resolver, &query, hint.artist, hint.title, token).await?
        }
    };
    let Some(mut found) = found else {
        return Ok(Metadata {
            title: hint.title.into(),
            artist: hint.artist.into(),
            provider: FILENAME_FALLBACK.into(),
            ..Default::default()
        });
    };
    if found.provider == "Shazam" {
        found.provider = "Shazam API".into();
    }
    // Losing a cache entry only costs another lookup.
    let _ = resolver.cache.put("metadata", &key, &found, METADATA_TTL);
    Ok(found)
}

/// Fills what recognition left empty from a text search for the same recording.
async fn complete(
    resolver: &Resolver,
    mut found: Metadata,
    token: &CancellationToken,
) -> Result<Metadata> {
    if !found.cover_url.is_empty() {
        return Ok(found);
    }
    let query = format!("{} {}", found.artist, found.title);
    if let Some(other) = search(resolver, &query, &found.artist, &found.title, token).await? {
        found.cover_url = other.cover_url;
        if found.album.is_empty() {
            found.album = other.album;
        }
        if found.release_date.is_empty() {
            found.release_date = other.release_date;
        }
    }
    Ok(found)
}

/// A provider failure is a miss; only cancellation stops the search.
fn miss(result: audio_metadata::Result<Metadata>) -> Result<Option<Metadata>> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(audio_metadata::Error::Cancelled) => Err(audio_metadata::Error::Cancelled.into()),
        Err(_) => Ok(None),
    }
}

async fn search(
    resolver: &Resolver,
    query: &str,
    artist: &str,
    title: &str,
    token: &CancellationToken,
) -> Result<Option<Metadata>> {
    // A title alone names many recordings, so only its exact title is evidence.
    let plausible =
        |found: &Metadata| !artist.is_empty() || normalize(&found.title) == normalize(title);
    let itunes = miss(resolver.itunes(query, artist, title, token).await)?.filter(plausible);
    if itunes.as_ref().is_some_and(|v| !v.cover_url.is_empty()) {
        return Ok(itunes);
    }
    let musicbrainz =
        miss(resolver.musicbrainz(query, artist, title, token).await)?.filter(plausible);
    Ok(match (itunes, musicbrainz) {
        (Some(mut found), other) => {
            found.cover_url = other.map(|v| v.cover_url).unwrap_or_default();
            Some(found)
        }
        (None, other) => other,
    })
}
