//! FORK: summarises every finished meeting in the background, with the
//! template chosen for that kind of meeting (Settings -> Templates). Upstream
//! only summarised when the meeting's page was opened straight after
//! recording.

use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::export::document::MeetingDoc;
use super::export::gather;
use super::templates::settings::{self, TemplateSettings};
use crate::database::repositories::setting::SettingsRepository;
use crate::state::AppState;

/// Frontend event `{ meeting_id, process_id }`: a background summary started.
pub const EVENT_STARTED: &str = "fork-summary-started";
/// Recordings shorter than this are not summarised automatically.
pub const MIN_SECONDS: f64 = 20.0;

#[derive(Debug, PartialEq)]
enum Decision {
    Start { template: String },
    Skip(&'static str),
}

/// The transcript as the summariser expects it: `[mm:ss] text` per line.
pub fn transcript_text(doc: &MeetingDoc) -> String {
    doc.segments
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| {
            // F8: say who is speaking when it is known ("Speaker" = unknown).
            let text = if s.speaker.is_empty() || s.speaker == "Speaker" {
                s.text.trim().to_string()
            } else {
                format!("{}: {}", s.speaker, s.text.trim())
            };
            match s.start_s {
                Some(start) => {
                    let total = start.max(0.0) as u64;
                    format!("[{:02}:{:02}] {}", total / 60, total % 60, text)
                }
                None => text,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// F8: the transcript with speaker names, for a meeting that has them. A
/// summary asked for from the meeting page uses this instead of the unlabelled
/// text the window sends, so "who said what" reaches the summary.
pub async fn labelled_text(pool: &sqlx::SqlitePool, meeting_id: &str) -> Option<String> {
    let labels = crate::fork::speakers::store::labels(pool, meeting_id)
        .await
        .ok()?;
    if labels.is_empty() {
        return None;
    }
    let (doc, _) = crate::fork::export::gather::load(pool, meeting_id)
        .await
        .ok()??;
    Some(transcript_text(&doc)).filter(|text| !text.trim().is_empty())
}

fn decide(
    settings: &TemplateSettings,
    doc: &MeetingDoc,
    summary_exists: bool,
    template_exists: impl Fn(&str) -> bool,
) -> Decision {
    if !settings.auto_summary {
        return Decision::Skip("automatic summaries are switched off");
    }
    if summary_exists {
        return Decision::Skip("it already has a summary or one is running");
    }
    if doc.duration_seconds.unwrap_or(0.0) < MIN_SECONDS {
        return Decision::Skip("it is shorter than 20 seconds");
    }
    if transcript_text(doc).is_empty() {
        return Decision::Skip("it has no transcript");
    }
    Decision::Start {
        template: settings.template_for(&doc.source, template_exists),
    }
}

async fn summary_exists(pool: &SqlitePool, meeting_id: &str) -> bool {
    sqlx::query_as::<_, (String,)>("SELECT status FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|(status,)| {
            matches!(
                status.to_lowercase().as_str(),
                "pending" | "processing" | "completed"
            )
        })
        .unwrap_or(false)
}

/// A meeting was saved and put into its folder: start its summary.
pub async fn meeting_saved<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let Some(pool) = app
        .try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
    else {
        return;
    };
    let doc = match gather::load(&pool, meeting_id).await {
        Ok(Some((doc, _))) => doc,
        _ => return,
    };
    let settings = settings::load(app);
    let exists = summary_exists(&pool, meeting_id).await;
    let template = match decide(&settings, &doc, exists, super::templates::library::exists) {
        Decision::Start { template } => template,
        Decision::Skip(reason) => {
            log::info!(
                "Meeting {} not summarised automatically: {}",
                meeting_id,
                reason
            );
            return;
        }
    };
    let config = match SettingsRepository::get_model_config(&pool).await {
        Ok(Some(config)) if !config.provider.is_empty() && !config.model.is_empty() => config,
        _ => {
            log::info!(
                "Meeting {} not summarised automatically: no summary model is set up",
                meeting_id
            );
            return;
        }
    };
    let started = crate::summary::commands::start_summary(
        app.clone(),
        pool,
        transcript_text(&doc),
        config.provider,
        config.model,
        meeting_id.to_string(),
        String::new(),
        template.clone(),
        None,
        40000,
        1000,
    )
    .await;
    match started {
        Ok(response) => {
            log::info!(
                "Summarising meeting {} in the background with template {}",
                meeting_id,
                template
            );
            let _ = app.emit(
                EVENT_STARTED,
                serde_json::json!({ "meeting_id": meeting_id, "process_id": response.process_id }),
            );
        }
        Err(e) => log::error!(
            "Could not start the summary of meeting {}: {}",
            meeting_id,
            e
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::export::document::test_support::sample_doc;
    use super::*;

    #[test]
    fn transcript_lines_carry_minutes_and_seconds() {
        let text = transcript_text(&sample_doc());
        assert!(
            text.contains("[03:12] Hello  there,\nhow are you?"),
            "{}",
            text
        );
        assert!(text.contains("[62:05] Over an hour in."), "{}", text);
        assert!(!text.ends_with('\n'), "blank segments are dropped");
    }

    #[test]
    fn a_normal_meeting_is_summarised_with_the_template_for_its_kind() {
        let mut settings = TemplateSettings::default();
        settings
            .per_source
            .insert("zoom".into(), "client_discovery".into());
        let mut doc = sample_doc();
        doc.source = "zoom".into();
        doc.duration_seconds = Some(1800.0);
        assert_eq!(
            decide(&settings, &doc, false, |_| true),
            Decision::Start {
                template: "client_discovery".into()
            }
        );
        doc.source = "manual".into();
        assert_eq!(
            decide(&settings, &doc, false, |_| true),
            Decision::Start {
                template: "standard_meeting".into()
            }
        );
    }

    #[test]
    fn short_empty_switched_off_or_already_summarised_meetings_are_skipped() {
        let settings = TemplateSettings::default();
        let mut doc = sample_doc();
        doc.duration_seconds = Some(1800.0);
        assert!(matches!(
            decide(&settings, &doc, true, |_| true),
            Decision::Skip(_)
        ));
        doc.duration_seconds = Some(19.0);
        assert!(matches!(
            decide(&settings, &doc, false, |_| true),
            Decision::Skip(_)
        ));
        doc.duration_seconds = Some(21.0);
        assert!(matches!(
            decide(&settings, &doc, false, |_| true),
            Decision::Start { .. }
        ));
        doc.duration_seconds = Some(1800.0);
        doc.segments.clear();
        assert!(matches!(
            decide(&settings, &doc, false, |_| true),
            Decision::Skip(_)
        ));
        let off = TemplateSettings {
            auto_summary: false,
            ..Default::default()
        };
        assert!(matches!(
            decide(&off, &sample_doc(), false, |_| true),
            Decision::Skip(_)
        ));
    }
}
