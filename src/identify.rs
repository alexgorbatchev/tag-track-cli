//! Identification policy: audio recognition first, then artist-checked text
//! searches, then the file name.
use crate::{CancellationToken, Result};
use audio_metadata::{
    cache::Cache,
    identity::normalize,
    metadata::{Metadata, Recognition, Resolver},
};
use serde::{Deserialize, Serialize};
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

/// How an online lookup ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lookup {
    /// The audio itself was recognized.
    Audio,
    /// A text search found the name.
    Text,
    /// Every service answered and none knows the recording.
    NoMatch,
    /// Nothing was found, and a service could not answer.
    Failed,
}

/// Who the recording is and how that was established. Cached as is.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Identity {
    #[serde(flatten)]
    pub metadata: Metadata,
    pub lookup: Lookup,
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
) -> Result<Identity> {
    audio_metadata::check_cancel(token)?;
    let key = format!(
        "{}:{}:{}:{}",
        Cache::file_key(path)?,
        hint.query,
        hint.artist,
        hint.title
    );
    if let Ok(Some(mut hit)) = resolver.cache.get::<Identity>("metadata", &key) {
        if !hit.metadata.provider.ends_with(CACHED) {
            hit.metadata.provider.push_str(CACHED);
        }
        return Ok(hit);
    }
    let recognized = resolver
        .identify(path, token, |found| {
            !found.title.is_empty() && !found.artist.is_empty()
        })
        .await?;
    let (found, lookup) = match recognized.metadata {
        Some(found) => (Some(complete(resolver, found, token).await?), Lookup::Audio),
        None => {
            let mut query = hint.query.replace('_', " ");
            if !query.to_lowercase().contains(&hint.artist.to_lowercase()) {
                query = format!("{} {query}", hint.artist);
            }
            let searched = search(resolver, &query, hint.artist, hint.title, token).await?;
            let lookup = if searched.metadata.is_some() {
                Lookup::Text
            } else if recognized.incomplete || searched.incomplete {
                Lookup::Failed
            } else {
                Lookup::NoMatch
            };
            (searched.metadata, lookup)
        }
    };
    let Some(mut found) = found else {
        return Ok(Identity {
            metadata: Metadata {
                title: hint.title.into(),
                artist: hint.artist.into(),
                provider: FILENAME_FALLBACK.into(),
                ..Default::default()
            },
            lookup,
        });
    };
    if found.provider == "Shazam" {
        found.provider = "Shazam API".into();
    }
    let identity = Identity {
        metadata: found,
        lookup,
    };
    // Losing a cache entry only costs another lookup.
    let _ = resolver
        .cache
        .put("metadata", &key, &identity, METADATA_TTL);
    Ok(identity)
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
    let searched = search(resolver, &query, &found.artist, &found.title, token).await?;
    if let Some(other) = searched.metadata {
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

/// A provider failure leaves the search incomplete; only cancellation stops it.
fn answer(result: audio_metadata::Result<Metadata>) -> Result<Recognition> {
    match result {
        Ok(found) => Ok(Recognition {
            metadata: Some(found),
            incomplete: false,
        }),
        Err(audio_metadata::Error::Cancelled) => Err(audio_metadata::Error::Cancelled.into()),
        Err(error) => Ok(Recognition {
            metadata: None,
            incomplete: error.is_unanswered(),
        }),
    }
}

async fn search(
    resolver: &Resolver,
    query: &str,
    artist: &str,
    title: &str,
    token: &CancellationToken,
) -> Result<Recognition> {
    // A title alone names many recordings, so only its exact title is evidence.
    let plausible =
        |found: &Metadata| !artist.is_empty() || normalize(&found.title) == normalize(title);
    let itunes = answer(resolver.itunes(query, artist, title, token).await)?;
    let from_itunes = itunes.metadata.filter(plausible);
    if from_itunes
        .as_ref()
        .is_some_and(|v| !v.cover_url.is_empty())
    {
        return Ok(Recognition {
            metadata: from_itunes,
            incomplete: false,
        });
    }
    let musicbrainz = answer(resolver.musicbrainz(query, artist, title, token).await)?;
    let metadata = match (from_itunes, musicbrainz.metadata.filter(plausible)) {
        (Some(mut found), other) => {
            found.cover_url = other.map(|v| v.cover_url).unwrap_or_default();
            Some(found)
        }
        (None, other) => other,
    };
    Ok(Recognition {
        metadata,
        incomplete: itunes.incomplete || musicbrainz.incomplete,
    })
}
