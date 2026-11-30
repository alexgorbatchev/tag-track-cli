use audio_metadata::metadata::Metadata;
use chrono::{DateTime, Utc};
use cli_event_stream::{CancellationToken, Reporter};
use serde::Serialize;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub struct MetadataInfo {
    pub title: String,
    pub artist: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub genre: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub release_date: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub release_year: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cover_art_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}
impl From<&Metadata> for MetadataInfo {
    fn from(v: &Metadata) -> Self {
        Self {
            title: v.title.clone(),
            artist: v.artist.clone(),
            album: v.album.clone(),
            genre: v.genre.clone(),
            release_date: v.release_date.clone(),
            release_year: v.release_year(),
            cover_art_url: v.cover_url.clone(),
            source: v.provider.clone(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ResultInfo {
    pub path: PathBuf,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub release_year: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub status: &'static str,
}
/// One NDJSON event. The reporter fills the job, sequence and percentage.
#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub job_id: String,
    pub sequence: u64,
    pub timestamp: DateTime<Utc>,
    pub r#type: &'static str,
    pub phase: String,
    pub step: usize,
    pub total_steps: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    pub percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<MetadataInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultInfo>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}
impl Event {
    pub fn new(
        kind: &'static str,
        phase: impl Into<String>,
        step: usize,
        total_steps: usize,
    ) -> Self {
        Self {
            job_id: String::new(),
            sequence: 0,
            timestamp: Utc::now(),
            r#type: kind,
            phase: phase.into(),
            step,
            total_steps,
            message: String::new(),
            percent: 0.0,
            metadata: None,
            result: None,
            error: String::new(),
        }
    }
}

const FIRST_PHASE: &str = "identify";

#[derive(Default)]
struct EnvelopeState {
    job_id: String,
    sequence: u64,
    percent: f64,
    phase: String,
}

/// Stamps events with the job, their order and the batch completion.
#[derive(Clone, Default)]
pub struct EnvelopeReporter {
    inner: Reporter,
    state: Arc<Mutex<EnvelopeState>>,
}
impl EnvelopeReporter {
    pub fn new(inner: Reporter, job_id: impl Into<String>) -> Self {
        Self {
            inner,
            state: Arc::new(Mutex::new(EnvelopeState {
                job_id: job_id.into(),
                ..Default::default()
            })),
        }
    }
    /// The unfinished file's phase, or the first phase before it starts.
    pub async fn phase(&self) -> String {
        let state = self.state.lock().await;
        match state.phase.as_str() {
            "" | "complete" => FIRST_PHASE.into(),
            phase => phase.into(),
        }
    }
    /// Emits in sequence order; an event that fails to send advances nothing.
    pub async fn emit(&self, mut event: Event, token: &CancellationToken) -> crate::Result<()> {
        let mut state = self.state.lock().await;
        if state.job_id.is_empty() {
            state.job_id = uuid::Uuid::new_v4().simple().to_string();
        }
        event.job_id.clone_from(&state.job_id);
        event.sequence = state.sequence + 1;
        event.percent = completion(&event, state.percent);
        let (percent, phase) = (event.percent, event.phase.clone());
        // A failed file leaves nothing in progress.
        let phase = if event.r#type == "error" {
            String::new()
        } else {
            phase
        };
        self.inner.emit(event, token).await?;
        state.sequence += 1;
        state.percent = percent;
        state.phase = phase;
        Ok(())
    }
}

/// Batch completion counts whole files and never decreases.
fn completion(event: &Event, reached: f64) -> f64 {
    const COMPLETE: f64 = 100.0;
    let files = match event.r#type {
        "complete" => event.step,
        "phase_start" => event.step.saturating_sub(1),
        _ => return reached,
    };
    let percent = COMPLETE * files as f64 / event.total_steps.max(1) as f64;
    percent.clamp(reached, COMPLETE)
}
