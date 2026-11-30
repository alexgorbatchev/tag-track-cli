//! Behavior that callers of the machine interface and earlier releases rely on.
#![cfg(unix)]
use audio_metadata::{
    cache::Cache,
    inspect::{Inspection, inspect},
    metadata::{Endpoints, Metadata, Resolver},
    process::Tools,
};
use axum::{
    Json, Router,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tag_track_cli::{
    Action, CancellationToken, Options, Workflow,
    cli::RunCache,
    identify::{FILENAME_FALLBACK, Hint, identify},
    progress::{EnvelopeReporter, Event},
    tags::{self, Edits},
    workflow::user_comment,
};

fn temp() -> tempfile::TempDir {
    tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/.tmp")).unwrap()
}
fn tools() -> Tools {
    Tools::new(
        std::env::var_os("PATH").unwrap(),
        std::env::current_dir().unwrap(),
    )
}
/// The tags one file carries before a test edits it.
const TAGS: [(&str, &str); 9] = [
    ("title", "Undertow"),
    ("artist", "Fenwick Rao"),
    ("album", "Fold Sessions"),
    ("date", "2024-05-06"),
    ("genre", "House"),
    ("comment", "Opener"),
    ("publisher", "Fold"),
    ("energy_x", "7"),
    ("track", "3/9"),
];
fn audio(path: &Path, tags: &[(&str, &str)]) {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"]);
    for (key, value) in tags {
        command.arg("-metadata").arg(format!("{key}={value}"));
    }
    match path.extension().and_then(|v| v.to_str()) {
        Some("mp3" | "MP3") => command.args(["-id3v2_version", "3", "-write_id3v1", "1"]),
        Some("aiff") => command.args(["-write_id3v2", "1"]),
        _ => &mut command,
    };
    assert!(command.arg("-y").arg(path).status().unwrap().success());
}
fn png(path: &Path) {
    image::RgbImage::new(40, 20).save(path).unwrap();
}
async fn read(path: &Path) -> Inspection {
    inspect(&tools(), path, &CancellationToken::new())
        .await
        .unwrap()
}
fn packets(path: &Path) -> Vec<u8> {
    Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-c", "copy", "-f", "hash", "-"])
        .output()
        .unwrap()
        .stdout
}
/// Every value ffprobe reports for a tag, whichever name or block stores it.
fn stored(path: &Path, name: &str) -> Vec<String> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format_tags:stream_tags"])
        .args(["-of", "default=nw=1"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("TAG:")?.split_once('='))
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.to_owned())
        .collect()
}
fn edit(path: &Path, edits: &Edits) -> tag_track_cli::Result<()> {
    tags::write(path, path, edits, &CancellationToken::new())
}
fn set(value: &str) -> Option<String> {
    Some(value.to_owned())
}

#[tokio::test]
async fn edits_change_only_their_fields_in_every_container() {
    let tmp = temp();
    for extension in ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aiff"] {
        let path = tmp.path().join(format!("track.{extension}"));
        audio(&path, &TAGS);
        let (before, sound) = (read(&path).await, packets(&path));
        edit(
            &path,
            &Edits {
                title: set("Undertow (Extended)"),
                ..Default::default()
            },
        )
        .unwrap();
        let mut expected = before.tags.clone();
        expected.insert("title".into(), "Undertow (Extended)".into());
        assert_eq!(read(&path).await.tags, expected, "{extension}");

        edit(
            &path,
            &Edits {
                date: set("2020-03-04"),
                genre: set("Techno"),
                comment: set("Closer"),
                ..Default::default()
            },
        )
        .unwrap();
        let after = read(&path).await;
        assert_eq!(
            (
                after.date.as_str(),
                after.genre.as_str(),
                after.artist.as_str()
            ),
            ("2020-03-04", "Techno", "Fenwick Rao"),
            "{extension}"
        );
        for (name, value) in [("comment", "Closer"), ("title", "Undertow (Extended)")] {
            let values = stored(&path, name);
            assert!(
                !values.is_empty() && values.iter().all(|v| v == value),
                "{extension} {name} {values:?}"
            );
        }
        assert_eq!(packets(&path), sound, "{extension}");

        let cleared = Edits {
            title: set(""),
            artist: set(""),
            album: set(""),
            genre: set(""),
            date: set(""),
            comment: set(""),
            ..Default::default()
        };
        edit(&path, &cleared).unwrap();
        for name in ["title", "artist", "album", "genre", "date", "comment"] {
            assert!(stored(&path, name).is_empty(), "{extension} {name}");
        }
        assert_eq!(
            after.tags.get("publisher"),
            read(&path).await.tags.get("publisher"),
            "{extension}"
        );
        assert_eq!(packets(&path), sound, "{extension}");
    }
}

#[tokio::test]
async fn a_new_cover_replaces_every_picture() {
    let tmp = temp();
    let cover = |value: u8| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 30, image::Rgb([value; 3])))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        audio_metadata::tag::square_art(&bytes.into_inner()).unwrap()
    };
    let covers = [cover(10), cover(200)];
    for extension in ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aiff"] {
        let path = tmp.path().join(format!("track.{extension}"));
        audio(&path, &TAGS);
        for cover in &covers {
            edit(
                &path,
                &Edits {
                    artwork: Some(cover.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let info = read(&path).await;
        assert_eq!((info.artwork_width, info.artwork_height), (1400, 1400));
        assert_eq!(info.title, "Undertow", "{extension}");
        use lofty::file::TaggedFileExt;
        let file = lofty::read_from_path(&path).unwrap();
        let pictures: Vec<_> = file.tags().iter().flat_map(|tag| tag.pictures()).collect();
        assert_eq!(pictures.len(), 1, "{extension}");
        assert_eq!(pictures[0].data(), covers[1], "{extension}");
    }
}

#[tokio::test]
async fn edits_read_old_tag_blocks_and_refuse_what_they_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = temp();
    // An MP3 with only a trailing ID3v1 block keeps its other values.
    let path = tmp.path().join("tagged.mp3");
    audio(&path, &TAGS);
    let legacy = tmp.path().join("legacy.mp3");
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-i"]).arg(&path);
    command.args(["-map_metadata", "-1", "-c", "copy", "-id3v2_version", "0"]);
    assert!(command.arg(&legacy).status().unwrap().success());
    let mut block = b"TAG".to_vec();
    for (value, width) in [
        ("Undertow", 30),
        ("Fenwick Rao", 30),
        ("", 30),
        ("2024", 4),
        ("", 31),
    ] {
        block.extend(value.bytes().chain(std::iter::repeat(0)).take(width));
    }
    let bytes = [std::fs::read(&legacy).unwrap(), block].concat();
    std::fs::write(&legacy, bytes).unwrap();
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o640)).unwrap();
    let title = Edits {
        title: set("New"),
        ..Default::default()
    };
    edit(&legacy, &title).unwrap();
    let info = read(&legacy).await;
    assert_eq!(
        (
            info.title.as_str(),
            info.artist.as_str(),
            info.date.as_str()
        ),
        ("New", "Fenwick Rao", "2024")
    );
    let bytes = std::fs::read(&legacy).unwrap();
    assert_ne!(&bytes[bytes.len() - 128..bytes.len() - 125], b"TAG");
    assert_eq!(
        std::fs::metadata(&legacy).unwrap().permissions().mode() & 0o777,
        0o640
    );

    // New tag blocks hold the values of the older ones they take precedence over.
    for extension in ["wav", "aiff"] {
        let path = tmp.path().join(format!("old.{extension}"));
        let mut command = Command::new("ffmpeg");
        command.args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"]);
        command.args([
            "-metadata",
            "title=Undertow",
            "-metadata",
            "artist=Fenwick Rao",
        ]);
        command.args([
            "-metadata",
            "date=2024-05-06",
            "-metadata",
            "comment=Opener",
        ]);
        assert!(command.arg(&path).status().unwrap().success());
        let mut cover = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 8))
            .write_to(&mut cover, image::ImageFormat::Png)
            .unwrap();
        let edits = Edits {
            artwork: Some(cover.into_inner()),
            ..title.clone()
        };
        edit(&path, &edits).unwrap();
        use lofty::{file::TaggedFileExt, tag::Accessor};
        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.tag(lofty::tag::TagType::Id3v2).unwrap();
        assert_eq!(tag.title().as_deref(), Some("New"), "{extension}");
        // ffmpeg writes only titles and comments as AIFF text.
        let (artist, date) = if extension == "wav" {
            (Some("Fenwick Rao"), Some("2024-05-06".to_owned()))
        } else {
            (None, None)
        };
        assert_eq!(tag.artist().as_deref(), artist, "{extension}");
        assert_eq!(tag.date().map(|v| v.to_string()), date, "{extension}");
        assert_eq!(tag.comment().as_deref(), Some("Opener"), "{extension}");
    }

    let adts = tmp.path().join("track.aac");
    audio(&adts, &[]);
    edit(&adts, &title).unwrap();

    for (name, content) in [("a.wma", &b"not audio"[..]), ("a.xyz", b"")] {
        let path = tmp.path().join(name);
        std::fs::write(&path, content).unwrap();
        assert!(edit(&path, &title).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), content);
    }
    let bad_date = Edits {
        date: set("unknown"),
        ..Default::default()
    };
    assert!(edit(&path, &bad_date).is_err());
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = tags::write(&path, &path, &title, &cancelled).unwrap_err();
    assert_eq!(tag_track_cli::exit_code(&error), 130);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 7);
}

#[test]
fn generated_provenance_is_not_user_text() {
    const TAGGED: &str = "Source: local file | Metadata: Shazam API | Tagged: 2026-01-02";
    const FETCHED: &str = "Source: https://e.x/a | Metadata: Shazam | Fetched: 2026-01-02";
    for (comment, user) in [
        ("", ""),
        ("Warm-up", "Warm-up"),
        (TAGGED, ""),
        (FETCHED, ""),
        ("Source: my crate", "Source: my crate"),
        ("a | Source: b", "a | Source: b"),
    ] {
        assert_eq!(user_comment(comment), user);
    }
    assert_eq!(user_comment(&format!("Warm-up | {TAGGED}")), "Warm-up");
    assert_eq!(user_comment(&format!("a | b | {FETCHED}")), "a | b");
}

struct Services {
    endpoints: Endpoints,
    requests: Arc<AtomicUsize>,
    server: tokio::task::JoinHandle<()>,
}
async fn services(shazam: Value, itunes: Value, recordings: Value) -> Services {
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let app = Router::new()
        .route(
            "/shazam",
            post(move || async move {
                count.fetch_add(1, Ordering::SeqCst);
                Json(shazam)
            }),
        )
        .route(
            "/acoustid",
            post(|| async { Json(json!({"status":"error"})) }),
        )
        .route(
            "/itunes",
            get(move || async move { Json(json!({ "results": itunes })) }),
        )
        .route(
            "/mb",
            get(move || async move { Json(json!({ "recordings": recordings })) }),
        )
        .route(
            "/covers/release/{id}",
            get(|| async {
                Json(json!({"images":[{"front":true,"image":"https://example.invalid/mb.jpg"}]}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let url = |p: &str| format!("{base}{p}").parse().unwrap();
    Services {
        endpoints: Endpoints {
            itunes: url("itunes"),
            musicbrainz: url("mb"),
            covers: url("covers/"),
            acoustid: url("acoustid"),
            shazam: shazam_client::Endpoints {
                recognition: Some(url("shazam")),
                ..Default::default()
            },
        },
        requests,
        server: tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }),
    }
}
impl Services {
    fn resolver(&self, cache: Cache) -> Resolver {
        Resolver::new(tools(), cache, self.endpoints.clone(), "tag-track-test").unwrap()
    }
}
fn song(artist: &str, title: &str) -> Value {
    json!({
        "trackName": title, "artistName": artist, "collectionName": "Album",
        "releaseDate": "2020-02-03T00:00:00Z", "artworkUrl100": "https://example.invalid/100x100bb.jpg",
    })
}
fn hint<'a>(query: &'a str, artist: &'a str, title: &'a str) -> Hint<'a> {
    Hint {
        query,
        artist,
        title,
    }
}

#[tokio::test]
async fn recognized_audio_wins_over_a_misleading_file_name() {
    let tmp = temp();
    let path = tmp.path().join("01 - Intro.flac");
    audio(&path, &[]);
    let services = services(
        json!({"track":{"title":"Space X","subtitle":"Boris Brejcha"}}),
        json!([song("Boris Brejcha", "Space X")]),
        json!([]),
    )
    .await;
    let resolver = services.resolver(Cache::new(tmp.path().join("cache"), true));
    let hint = hint("01 - Intro", "01", "Intro");
    let token = CancellationToken::new();
    let found = identify(&resolver, &path, &hint, &token).await.unwrap();
    assert_eq!(found.artist, "Boris Brejcha");
    assert_eq!(found.provider, "Shazam API");
    assert_eq!(found.album, "Album");
    assert_eq!(found.release_date, "2020-02-03");
    assert_eq!(found.cover_url, "https://example.invalid/1400x1400bb.jpg");
    let again = identify(&resolver, &path, &hint, &token).await.unwrap();
    assert_eq!(again.provider, "Shazam API [cached]");
    assert_eq!(services.requests.load(Ordering::SeqCst), 1);
    services.server.abort();
}

#[tokio::test]
async fn text_searches_require_the_artist_or_an_exact_title() {
    let tmp = temp();
    let path = tmp.path().join("Silence.flac");
    audio(&path, &[]);
    let services = services(
        json!({"matches":[]}),
        json!([
            song("Marshmello", "Silence (feat. Khalid)"),
            song("Hiroshi Yoshimura", "Silence"),
        ]),
        json!([{"title":"Yoshimura","artist-credit":[{"name":"Someone"}],"releases":[{"id":"r"}]}]),
    )
    .await;
    let resolver = services.resolver(Cache::new(tmp.path().join("cache"), true));
    let token = CancellationToken::new();
    let found = identify(
        &resolver,
        &path,
        &hint("Silence", "Hiroshi Yoshimura", "Silence"),
        &token,
    )
    .await
    .unwrap();
    assert_eq!(
        (found.artist.as_str(), found.title.as_str()),
        ("Hiroshi Yoshimura", "Silence")
    );
    assert_eq!(found.provider, "iTunes API");
    let long = "Hiroshi Yoshimura (吉村弘) ~ Horizon I've Ever Seen Before";
    for (query, artist, title) in [
        ("Silence", "", "Silence"),
        (long, "", long),
        ("Silence", "Nobody", "Silence"),
    ] {
        let found = identify(&resolver, &path, &hint(query, artist, title), &token)
            .await
            .unwrap();
        assert_eq!(found.provider, FILENAME_FALLBACK, "{query} {artist}");
        assert_eq!(
            (found.artist.as_str(), found.title.as_str()),
            (artist, title)
        );
    }
    services.server.abort();
}

#[tokio::test]
async fn musicbrainz_supplies_missing_covers_and_a_fallback_is_not_cached() {
    let tmp = temp();
    let path = tmp.path().join("Artist - Song.flac");
    audio(&path, &[]);
    let mut without_cover = song("Artist", "Song");
    without_cover["artworkUrl100"] = json!("");
    let recording = json!([{"title":"Song","artist-credit":[{"name":"Artist"}],
        "releases":[{"id":"r","title":"MB Album","date":"2019"}]}]);
    let root = tmp.path().join("cache");
    let hint = hint("Artist - Song", "Artist", "Song");
    let token = CancellationToken::new();
    for attempt in 0..2 {
        let offline = services(json!({"matches":[]}), json!([]), json!([])).await;
        let resolver = offline.resolver(Cache::new(root.clone(), true));
        let found = identify(&resolver, &path, &hint, &token).await.unwrap();
        assert_eq!(found.provider, FILENAME_FALLBACK, "attempt {attempt}");
        offline.server.abort();
    }
    for (itunes, provider, album) in [
        (json!([without_cover]), "iTunes API", "Album"),
        (json!([]), "MusicBrainz API", "MB Album"),
    ] {
        let services = services(json!({"matches":[]}), itunes, recording.clone()).await;
        let resolver = services.resolver(Cache::new(root.clone(), false));
        let found = identify(&resolver, &path, &hint, &token).await.unwrap();
        assert_eq!(
            (found.provider.as_str(), found.album.as_str()),
            (provider, album)
        );
        assert_eq!(found.cover_url, "https://example.invalid/mb.jpg");
        services.server.abort();
    }
}

#[test]
fn refresh_replaces_cached_entries_and_no_cache_touches_nothing() {
    let tmp = temp();
    let root = tmp.path().join("cache");
    let ttl = Duration::from_secs(60);
    let get = |cache: &Cache| cache.get::<String>("ns", "key").unwrap();
    let shared = Cache::new(root.clone(), true);
    shared.put("ns", "key", &"old", ttl).unwrap();

    let refresh = RunCache::open(root.clone(), true, false);
    assert_eq!(get(&refresh.cache()), None);
    refresh.cache().put("ns", "key", &"new", ttl).unwrap();
    refresh.cache().put("other", "key", &"new", ttl).unwrap();
    assert_eq!(get(&refresh.cache()).as_deref(), Some("new"));
    assert_eq!(get(&shared).as_deref(), Some("old"));
    refresh.publish().unwrap();
    assert_eq!(get(&shared).as_deref(), Some("new"));
    let names: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");

    for (refresh, disabled) in [(true, true), (false, true)] {
        let cache = RunCache::open(root.clone(), refresh, disabled);
        assert_eq!(get(&cache.cache()), None);
        cache.cache().put("ns", "key", &"ignored", ttl).unwrap();
        cache.publish().unwrap();
        assert_eq!(get(&shared).as_deref(), Some("new"));
    }
    let plain = RunCache::open(root.clone(), false, false);
    assert_eq!(get(&plain.cache()).as_deref(), Some("new"));
    // An unusable cache directory disables caching.
    let file = tmp.path().join("file");
    std::fs::write(&file, "").unwrap();
    let cache = RunCache::open(file.join("cache"), false, false);
    cache.cache().put("ns", "key", &"ignored", ttl).unwrap();
    assert_eq!(get(&cache.cache()), None);
}

fn seed(root: &Path, path: &Path, artist: &str, title: &str) {
    let query = path.file_stem().unwrap().to_str().unwrap();
    let key = Cache::file_key(path).unwrap();
    let metadata = Metadata {
        title: title.into(),
        artist: artist.into(),
        provider: "Fixture".into(),
        ..Default::default()
    };
    Cache::new(root.to_owned(), true)
        .put(
            "metadata",
            &format!("{key}:{query}:{artist}:{title}"),
            &metadata,
            Duration::from_secs(60),
        )
        .unwrap();
}
fn cached_workflow(path: &Path, metadata: &Metadata) -> Workflow {
    let cache = Cache::new(path.parent().unwrap().join("cache"), true);
    let query = path.file_stem().unwrap().to_str().unwrap();
    let (artist, title) = query.split_once(" - ").unwrap_or(("", query));
    let key = Cache::file_key(path).unwrap();
    cache
        .put(
            "metadata",
            &format!("{key}:{query}:{artist}:{title}"),
            metadata,
            Duration::from_secs(60),
        )
        .unwrap();
    Workflow {
        resolver: Resolver::new(tools(), cache, Endpoints::default(), "test").unwrap(),
    }
}

#[tokio::test]
async fn identified_updates_keep_user_text_and_unknown_tags_and_name_files_like_before() {
    let tmp = temp();
    let path = tmp.path().join("Artist - Song.MP3");
    audio(&path, &TAGS);
    let flow = cached_workflow(
        &path,
        &Metadata {
            title: "Song / Two [Extended Mix]".into(),
            artist: "Artist".into(),
            provider: "Fixture".into(),
            // Nothing listens here: an unavailable provider cover is optional.
            cover_url: "http://127.0.0.1:9/cover.jpg".into(),
            ..Default::default()
        },
    );
    let token = CancellationToken::new();
    let run = |options: Options| {
        let (flow, path, token) = (&flow, &path, &token);
        async move {
            flow.process(path, &options, &EnvelopeReporter::default(), 1, 1, token)
                .await
        }
    };
    let out = |name: &str| Some(tmp.path().join(name));
    let outcome = run(Options {
        out_dir: out("a"),
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(outcome.warning.unwrap().contains("127.0.0.1"));
    assert_eq!(
        outcome.path,
        tmp.path().join("a/Artist - Song _ Two [Extended Mix].mp3")
    );
    let info = read(&outcome.path).await;
    assert_eq!(info.album, "Fold Sessions");
    assert_eq!(info.date, "2024-05-06");
    let today = chrono::Utc::now().format("%Y-%m-%d");
    assert_eq!(
        info.comment,
        format!("Opener | Source: local file | Metadata: Fixture [cached] | Tagged: {today}")
    );
    let cleared = run(Options {
        out_dir: out("b"),
        comment: set(""),
        album: set(""),
        ..Default::default()
    })
    .await
    .unwrap();
    let info = read(&cleared.path).await;
    assert_eq!((info.comment.as_str(), info.album.as_str()), ("", ""));
    // A requested cover is not optional.
    let error = run(Options {
        out_dir: out("c"),
        artwork: set("http://127.0.0.1:9/cover.jpg"),
        ..Default::default()
    })
    .await
    .unwrap_err();
    assert!(error.to_string().contains("127.0.0.1"), "{error}");
    assert!(!tmp.path().join("c").exists());
    let unnamed = run(Options {
        out_dir: out("d"),
        artist: set(""),
        ..Default::default()
    })
    .await
    .unwrap();
    assert_eq!(unnamed.path, tmp.path().join("d/Artist - Song.mp3"));
}

#[tokio::test]
async fn covers_in_formats_the_image_library_lacks_are_decoded() {
    let tmp = temp();
    let path = tmp.path().join("song.flac");
    audio(&path, &[]);
    let cover = tmp.path().join("cover.bmp");
    assert!(
        Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "color=s=64x32"])
            .args(["-frames:v", "1"])
            .arg(&cover)
            .status()
            .unwrap()
            .success()
    );
    let broken = tmp.path().join("broken.png");
    std::fs::write(&broken, "not an image").unwrap();
    let flow = cached_workflow(&path, &Metadata::default());
    let run = |cover: &Path| {
        let options = Options {
            action: Action::Artwork,
            artwork: set(cover.to_str().unwrap()),
            ..Default::default()
        };
        let (flow, path) = (&flow, &path);
        async move {
            flow.process(
                path,
                &options,
                &EnvelopeReporter::default(),
                1,
                1,
                &CancellationToken::new(),
            )
            .await
        }
    };
    let outcome = run(&cover).await.unwrap();
    assert_eq!(read(&outcome.path).await.artwork_width, 1400);
    assert!(run(&broken).await.is_err());
}

#[tokio::test]
async fn progress_counts_whole_files_and_never_decreases() {
    use tokio::io::AsyncReadExt;
    let (mut read, write) = tokio::io::duplex(65536);
    let reporter = EnvelopeReporter::new(cli_event_stream::Reporter::writer(write), "");
    let token = CancellationToken::new();
    assert_eq!(reporter.phase().await, "identify");
    for (kind, phase, step) in [
        ("phase_start", "identify", 1),
        ("tagged", "tag", 1),
        ("complete", "complete", 1),
        ("phase_start", "identify", 2),
        ("artwork_downloaded", "artwork", 2),
        ("error", "artwork", 2),
        ("phase_start", "identify", 1),
        ("complete", "complete", 4),
    ] {
        if kind == "error" {
            assert_eq!(reporter.phase().await, "artwork");
        }
        reporter
            .emit(Event::new(kind, phase, step, 4), &token)
            .await
            .unwrap();
        if kind == "error" {
            assert_eq!(reporter.phase().await, "identify");
        }
    }
    drop(reporter);
    let mut raw = String::new();
    read.read_to_string(&mut raw).await.unwrap();
    let events: Vec<Value> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let percents: Vec<f64> = events
        .iter()
        .map(|e| e["percent"].as_f64().unwrap())
        .collect();
    assert_eq!(
        percents,
        [0.0, 0.0, 25.0, 25.0, 25.0, 25.0, 25.0, 100.0],
        "{raw}"
    );
    let job = events[0]["job_id"].as_str().unwrap();
    assert!(!job.is_empty());
    assert!(events.iter().all(|e| e["job_id"] == job));
    assert!(events.windows(2).all(
        |pair| pair[1]["sequence"].as_u64() == pair[0]["sequence"].as_u64().map(|v| v + 1)
    ));
}

/// The executable with isolated caches and providers that cannot be reached.
struct Cli {
    tmp: tempfile::TempDir,
}
impl Cli {
    fn new() -> Self {
        Self { tmp: temp() }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
    fn command(&self, agent: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tag-track"));
        command
            .current_dir(self.tmp.path())
            .stdin(std::process::Stdio::null())
            .env("AGENT", agent)
            .env("XDG_CACHE_HOME", self.path("xdg-cache"))
            .env("XDG_DATA_HOME", self.path("xdg-data"))
            .env_remove("TAG_TRACK_PROGRESS_TARGET");
        for name in ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"] {
            command.env(name, "http://127.0.0.1:9");
        }
        command
    }
    fn run(&self, args: &[&str]) -> Output {
        self.command("1").args(args).output().unwrap()
    }
    fn json(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = self.run(args);
        let value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
            panic!(
                "{e}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (output.status.code(), value)
    }
    fn text(&self, agent: &str, args: &[&str]) -> String {
        let output = self.command(agent).args(args).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }
}

#[tokio::test]
async fn json_edits_report_existing_tags_and_write_only_what_was_given() {
    let cli = Cli::new();
    audio(&cli.path("in.flac"), &TAGS);
    let (code, batch) = cli.json(&[
        "--json",
        "track",
        "update",
        "--out-dir",
        "work",
        "--title",
        "-Undertow",
        "--artist",
        "",
        "--no-lookup",
        "--",
        "in.flac",
    ]);
    assert_eq!(code, Some(0));
    let expected = json!({"status":"success","results":[{
        "input_file":"in.flac","output_file":"work/in.flac","status":"success",
        "metadata":{"title":"-Undertow","artist":"","album":"Fold Sessions","genre":"House",
            "comment":"Opener","releaseDate":"2024-05-06","releaseYear":"2024",
            "source":"Existing tags","fetchedAt":"0001-01-01T00:00:00Z"}}]});
    assert_eq!(batch, expected);
    let info = read(&cli.path("work/in.flac")).await;
    assert_eq!(
        (info.title.as_str(), info.artist.as_str()),
        ("-Undertow", "")
    );
    assert_eq!(info.tags["energy_x"], "7");

    // Flags may precede the command, and the last repetition wins.
    let (code, batch) = cli.json(&[
        "--progress-target",
        "stderr",
        "--no-lookup",
        "--dry-run",
        "--json",
        "track",
        "update",
        "--date",
        "2020",
        "--date",
        "2020-03",
        "in.flac",
    ]);
    assert_eq!(code, Some(0));
    let result = &batch["results"][0];
    assert_eq!(result["dry_run"], true);
    assert!(result.get("output_file").is_none());
    assert_eq!(result["metadata"]["releaseDate"], "2020-03");
    assert_eq!(read(&cli.path("in.flac")).await.date, "2024-05-06");
}

#[test]
fn json_failures_name_every_file() {
    let cli = Cli::new();
    audio(&cli.path("in.flac"), &TAGS);
    let failures = |args: &[&str], error: &str, files: &[&str]| {
        let (code, batch) = cli.json(args);
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(batch["status"], "error");
        let results = batch["results"].as_array().unwrap();
        let names: Vec<_> = results.iter().map(|r| &r["input_file"]).collect();
        assert_eq!(names, files, "{args:?}");
        for result in results {
            assert_eq!(result["status"], "error");
            let text = result["error"].as_str().unwrap();
            assert!(text.contains(error), "{args:?}: {text}");
        }
    };
    failures(&["--json"], "at least one input file is required", &[""]);
    failures(
        &["artwork", "embed", "--json", "a", "b"],
        "must specify artwork",
        &["a", "b"],
    );
    failures(
        &[
            "--json",
            "--no-lookup",
            "--source-url",
            "https://e.x",
            "in.flac",
        ],
        "--source-url records lookup provenance",
        &["in.flac"],
    );
    failures(
        &["--json", "--date", "2026-02-30", "in.flac"],
        "must be YYYY",
        &["in.flac"],
    );
    for target in ["nope", "http://bad"] {
        failures(
            &["--json", "--progress-target", target, "in.flac"],
            "invalid progress target",
            &["in.flac"],
        );
    }
    failures(
        &["--json", "--progress-socket", "missing.sock", "in.flac"],
        "No such file",
        &["in.flac"],
    );
    failures(
        &["--json", "track", "inspect", "missing.flac"],
        "No such file",
        &["missing.flac"],
    );
    failures(
        &["--json", "track", "update", "missing.flac"],
        "file not found or is directory",
        &["missing.flac"],
    );
    let output = cli
        .command("1")
        .env("PATH", cli.path("empty"))
        .args(["--json", "track", "inspect", "in.flac"])
        .output()
        .unwrap();
    let batch: Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = batch["results"][0]["error"].as_str().unwrap();
    assert!(error.contains("required dependencies: ffmpeg"), "{error}");

    // One bad file does not stop the others.
    let (code, batch) = cli.json(&[
        "--json",
        "--no-lookup",
        "--genre",
        "Minimal",
        "missing.flac",
        "in.flac",
    ]);
    assert_eq!(code, Some(1));
    assert_eq!(batch["results"][0]["status"], "error");
    assert_eq!(batch["results"][1]["output_file"], "in.flac");
}

#[test]
fn json_inspection_and_artwork_results() {
    let cli = Cli::new();
    audio(&cli.path("in.m4a"), &TAGS);
    png(&cli.path("c.png"));
    let (code, batch) = cli.json(&[
        "--json",
        "artwork",
        "embed",
        "--out-dir",
        "work",
        "--url",
        "missing.png",
        "--artwork",
        "c.png",
        "--",
        "in.m4a",
    ]);
    assert_eq!(code, Some(0), "{batch}");
    let result = &batch["results"][0];
    let output = "work/Fenwick Rao - Undertow.m4a";
    assert_eq!(result["output_file"], output);
    assert_eq!(result["metadata"]["coverArtUrl"], "c.png");
    assert_eq!(result["metadata"]["source"], "Direct Artwork");
    let (code, batch) = cli.json(&["--json", "track", "inspect", "--", output]);
    assert_eq!(code, Some(0));
    let info = &batch["results"][0]["inspection"];
    for (key, value) in [
        ("path", json!(output)),
        ("filename", json!("Fenwick Rao - Undertow.m4a")),
        ("codec", json!("aac")),
        ("duration", json!(1_000_000_000)),
        ("duration_seconds", json!(1.0)),
        ("channels", json!(1)),
        ("title", json!("Undertow")),
        ("date", json!("2024-05-06")),
        ("has_artwork", json!(true)),
        ("artwork_width", json!(1400)),
        ("is_square_artwork", json!(true)),
    ] {
        assert_eq!(info[key], value, "{key}");
    }
    assert_eq!(info["raw_tags"]["album"], "Fold Sessions");
}

#[test]
fn text_results_for_people_and_agents() {
    let cli = Cli::new();
    audio(&cli.path("Artist - Song.flac"), &TAGS);
    png(&cli.path("c.png"));
    let file = "Artist - Song.flac";
    assert_eq!(
        cli.text(
            "0",
            &[
                "--no-lookup",
                "--genre",
                "G",
                "--comment",
                "C",
                "--cover",
                "c.png",
                file
            ]
        ),
        "  - edited: genre, comment, artwork\nDONE: Artist - Song.flac\n"
    );
    assert_eq!(
        cli.text("0", &["--no-lookup", file]),
        "  - edited: no tags\nDONE: Artist - Song.flac\n"
    );
    assert_eq!(
        cli.text(
            "1",
            &["track", "update", "--no-lookup", "--artist", "A", file]
        ),
        "file: Artist - Song.flac\ntitle: Undertow\nartist: A\nalbum: Fold Sessions\nyear: 2024\nsource: Existing tags\noutput: Artist - Song.flac\n"
    );
    seed(
        &cli.path("xdg-cache/tag-track"),
        &cli.path(file),
        "Artist",
        "T",
    );
    assert_eq!(
        cli.text("1", &["track", "update", "--dry-run", "--title", "T", file]),
        "file: Artist - Song.flac\ntitle: T\nartist: Artist\nalbum: \nyear: \nsource: Fixture [cached]\ncover_art: \ndry_run: true\n"
    );
    seed(
        &cli.path("xdg-cache/tag-track"),
        &cli.path(file),
        "Artist",
        "Song",
    );
    assert_eq!(
        cli.text("0", &["--dry-run", file]),
        "Preview for Artist - Song.flac:\n  Artist: Artist\n  Title: Song\n  Source: Fixture [cached]\n  [DRY RUN - file was not modified]\n\n"
    );
    assert_eq!(
        cli.text("0", &["-o", "out", file]),
        "  - matched: \"Artist - Song\" (, )\n  - source: Fixture [cached]\nDONE: out/Artist - Song.flac\n"
    );
    let embed = ["artwork", "embed", "-o", "art", "--artwork", "c.png", file];
    assert_eq!(
        cli.text("1", &embed),
        "file: Artist - Song.flac\nartwork: c.png\nstatus: ok\noutput: art/A - Undertow.flac\n"
    );
    let again = "destination already exists: art/A - Undertow.flac";
    assert_eq!(
        cli.text("0", &embed),
        format!("[ERROR] Embedding artwork on {file}: {again}\n")
    );
    assert_eq!(
        cli.text("1", &embed),
        format!("file: {file}\nstatus: error\nerror: {again}\n")
    );
    assert_eq!(
        cli.text("1", &["track", "inspect", "-", "missing.flac"]),
        "file: missing.flac\nstatus: error\nerror: No such file or directory (os error 2)\n"
    );
    let inspection = cli.text("1", &["track", "inspect", file]);
    assert!(inspection.contains("\nduration: 1s\n"), "{inspection}");
    assert!(
        inspection
            .ends_with("has_artwork: true\nartwork_dimensions: 1400x1400\nartwork_square: true\n")
    );
    // Progress on standard output replaces text, and JSON follows it.
    let events = cli.text("0", &["--progress-target", "stdout", "--no-lookup", file]);
    assert!(events.lines().all(|line| line.starts_with("{\"job_id\"")));
    let both = cli.text(
        "0",
        &[
            "--json",
            "--job-id",
            "J",
            "--progress-target",
            "stdout",
            "--no-lookup",
            file,
        ],
    );
    let lines: Vec<Value> = both
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0]["job_id"], "J");
    assert_eq!(lines.last().unwrap()["status"], "success");
}

#[test]
fn command_groups_and_empty_input_show_their_own_help() {
    let cli = Cli::new();
    for (args, usage) in [
        (vec![], "Usage:\n  tag-track [OPTIONS]"),
        (vec!["track"], "tag-track track [OPTIONS]"),
        (vec!["artwork"], "tag-track artwork [OPTIONS]"),
        (vec!["self"], "tag-track self [OPTIONS]"),
        (
            vec!["track", "inspect"],
            "tag-track track inspect [OPTIONS]",
        ),
        (
            vec!["artwork", "embed", "-"],
            "tag-track artwork embed [OPTIONS]",
        ),
    ] {
        let output = cli.command("0").args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(usage), "{text}");
    }
}

#[test]
fn cancellation_reports_unfinished_files_and_ends_the_job() {
    let cli = Cli::new();
    audio(&cli.path("Artist - Song.flac"), &[]);
    audio(&cli.path("second.flac"), &[]);
    let bin = cli.path("bin");
    std::fs::create_dir(&bin).unwrap();
    // ffmpeg answers the version check and then never finishes decoding.
    for name in ["ffmpeg", "ffprobe"] {
        use std::os::unix::fs::PermissionsExt;
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in -version) echo '{name} version 8.0';; *) touch '{}'; exec sleep 30;; esac\n",
            cli.path("started").display()
        );
        std::fs::write(bin.join(name), script).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths(
        [bin]
            .into_iter()
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let child = cli
        .command("1")
        .env("PATH", path)
        .args(["--json", "--progress-target", "stderr"])
        .args(["Artist - Song.flac", "second.flac"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !cli.path("started").exists() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: the child is still owned by this test.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130));
    let batch: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(batch["status"], "error");
    assert_eq!(batch["results"].as_array().unwrap().len(), 2);
    let events = String::from_utf8(output.stderr).unwrap();
    let last = events
        .lines()
        .rfind(|line| line.starts_with('{'))
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .unwrap();
    assert_eq!(
        (&last["type"], &last["error"]),
        (&json!("error"), &json!("cancelled"))
    );
}

#[test]
fn a_lost_progress_consumer_fails_the_remaining_files() {
    use std::io::{BufRead, BufReader};
    let cli = Cli::new();
    audio(&cli.path("a.flac"), &TAGS);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let target = format!("tcp://{}", listener.local_addr().unwrap());
    let consumer = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        line
    });
    let mut args = vec!["--json", "--no-lookup", "--progress-target", &target];
    args.extend(std::iter::repeat_n("a.flac", 40));
    let (code, batch) = cli.json(&args);
    assert!(consumer.join().unwrap().contains("phase_start"));
    assert_eq!(code, Some(1));
    assert_eq!(batch["status"], "error");
    assert_eq!(batch["results"].as_array().unwrap().len(), 40);
}
