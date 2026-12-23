//! Loopback provider responses for explicitly configured evaluation runs.
use crate::{Error, Result};
use audio_metadata::metadata::Endpoints;
use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::{env, io::ErrorKind, net::Ipv4Addr, path::PathBuf, time::Duration};
use tokio::{fs::OpenOptions, net::TcpListener, task::JoinHandle};

const SCENARIO: &str = "TAG_TRACK_FIXTURE";
const STATE_DIR: &str = "TAG_TRACK_FIXTURE_STATE";
const COVER_URL: &str = "TAG_TRACK_FIXTURE_COVER_URL";
const COVER: &[u8] = include_bytes!("fixtures/cover.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Match,
    NoMatch,
    Delayed,
    Transient,
    Unavailable,
}

pub(super) struct Config {
    scenario: Scenario,
    pub(super) state_dir: PathBuf,
    cover_url: Option<String>,
}

impl Config {
    pub(super) fn from_env() -> Result<Option<Self>> {
        let state = env::var_os(STATE_DIR);
        let cover = env::var_os(COVER_URL);
        let Some(name) = env::var_os(SCENARIO) else {
            if state.is_some() || cover.is_some() {
                return Err(Error::Invalid(format!(
                    "{STATE_DIR} and {COVER_URL} require {SCENARIO}"
                )));
            }
            return Ok(None);
        };
        let scenario = match name.to_str() {
            Some("match") => Scenario::Match,
            Some("no-match") => Scenario::NoMatch,
            Some("delayed") => Scenario::Delayed,
            Some("transient-error-then-success") => Scenario::Transient,
            Some("unavailable") => Scenario::Unavailable,
            _ => {
                return Err(Error::Invalid(format!(
                    "{SCENARIO} must be match, no-match, delayed, transient-error-then-success, or unavailable"
                )));
            }
        };
        let state_dir = state
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| Error::Invalid(format!("{STATE_DIR} must be an absolute directory")))?;
        let cover_url = cover
            .map(|value| {
                value
                    .to_str()
                    .and_then(|value| {
                        let url = Url::parse(value).ok()?;
                        (url.scheme() == "http"
                            && url.host_str() == Some("127.0.0.1")
                            && url.port().is_some_and(|port| port != 0)
                            && url.username().is_empty()
                            && url.password().is_none()
                            && url.fragment().is_none()
                            // The metadata parser rewrites Shazam's artwork size suffixes.
                            && !["400x400cc.jpg", "800x800cc.jpg"]
                                .iter()
                                .any(|suffix| value.contains(suffix)))
                        .then(|| value.to_owned())
                    })
                    .ok_or_else(|| {
                        Error::Invalid(format!(
                            "{COVER_URL} must be an HTTP URL at 127.0.0.1 with an explicit non-default port, without credentials, a fragment, or a Shazam artwork size suffix"
                        ))
                    })
            })
            .transpose()?;
        std::fs::create_dir_all(&state_dir)
            .and_then(|()| tempfile::NamedTempFile::new_in(&state_dir))
            .map_err(|error| Error::Invalid(format!("opening {STATE_DIR}: {error}")))?;

        Ok(Some(Self {
            scenario,
            state_dir,
            cover_url,
        }))
    }

    pub(super) fn validate_artwork(&self, artwork: &str) -> Result<()> {
        if (artwork.starts_with("http://") || artwork.starts_with("https://"))
            && self.cover_url.as_deref() != Some(artwork)
        {
            return Err(Error::Invalid(format!(
                "fixture mode accepts a local artwork file or the URL in {COVER_URL}"
            )));
        }
        Ok(())
    }

    pub(super) async fn start(&self) -> Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let base = format!("http://{}", listener.local_addr()?);
        let endpoint = |path: &str| {
            format!("{base}{path}")
                .parse::<Url>()
                .expect("loopback address and literal path are a valid URL")
        };
        let shazam_url = endpoint("/shazam");
        let uri: Uri = shazam_url.as_str().parse().expect("valid HTTP URI");
        // The pinned Shazam client uses the system proxy matcher internally.
        if hyper_util::client::proxy::matcher::Matcher::from_system()
            .intercept(&uri)
            .is_some()
        {
            return Err(Error::Invalid(
                "fixture recognition requires bypassing the HTTP proxy for 127.0.0.1 (set NO_PROXY)".into(),
            ));
        }
        let endpoints = Endpoints {
            itunes: endpoint("/itunes"),
            musicbrainz: endpoint("/musicbrainz"),
            covers: endpoint("/covers/"),
            acoustid: endpoint("/acoustid"),
            shazam: shazam_client::Endpoints {
                web: endpoint("/"),
                discovery: endpoint("/"),
                cdn: endpoint("/"),
                recognition: Some(shazam_url),
                locations: Some(endpoint("/locations")),
            },
        };
        let app = Router::new()
            .route("/shazam", post(recognize))
            .route(
                "/acoustid",
                post(|| async { Json(json!({"status": "ok", "results": []})) }),
            )
            .route("/itunes", get(|| async { Json(json!({"results": []})) }))
            .route(
                "/musicbrainz",
                get(|| async { Json(json!({"recordings": []})) }),
            )
            .route(
                "/covers/{kind}/{id}",
                get(|| async { Json(json!({"images": []})) }),
            )
            .route(
                "/cover.png",
                get(|| async { ([(header::CONTENT_TYPE, "image/png")], COVER) }),
            )
            .with_state(Recognition {
                scenario: self.scenario,
                marker: self.state_dir.join("shazam-failed-once"),
                cover_url: self
                    .cover_url
                    .clone()
                    .unwrap_or_else(|| format!("{base}/cover.png")),
            });
        let task = tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(Server { endpoints, task })
    }
}

pub(super) struct Server {
    pub(super) endpoints: Endpoints,
    task: JoinHandle<std::io::Result<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone)]
struct Recognition {
    scenario: Scenario,
    marker: PathBuf,
    cover_url: String,
}

async fn recognize(State(state): State<Recognition>, Json(body): Json<Value>) -> Response {
    let fingerprint = body["signature"]["uri"]
        .as_str()
        .and_then(|uri| shazam_client::signature::Signature::from_uri(uri).ok());
    if fingerprint.is_none_or(|signature| signature.number_samples == 0) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match state.scenario {
        Scenario::Match => {}
        Scenario::NoMatch => return Json(json!({"matches": []})).into_response(),
        Scenario::Unavailable => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Scenario::Delayed => tokio::time::sleep(Duration::from_secs(2)).await,
        Scenario::Transient => {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&state.marker)
                .await
            {
                Ok(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
    }
    Json(json!({
        "track": {
            "title": "Fixture Track",
            "subtitle": "Fixture Artist",
            "images": {"coverart": state.cover_url},
            "genres": {"primary": "Electronic"},
            "sections": [{"metadata": [
                {"title": "Album", "text": "Fixture Album"},
                {"title": "Released", "text": "2020-02-03"}
            ]}]
        }
    }))
    .into_response()
}
