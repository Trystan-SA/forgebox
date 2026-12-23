use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};

use crate::error::{Error, Result};
use crate::form::Attachment;
use crate::work::{Move, Unit, UnitState};

pub const MAX_TEXT: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Opened,
    Received,
    Sent,
    Taken,
    Moved,
    State,
    Prompt,
    Setup,
    Thought,
    Action,
    Result,
    Output,
    Changes,
    Failed,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Received => "received",
            Self::Sent => "sent",
            Self::Taken => "taken",
            Self::Moved => "moved",
            Self::State => "state",
            Self::Prompt => "prompt",
            Self::Setup => "setup",
            Self::Thought => "thought",
            Self::Action => "action",
            Self::Result => "result",
            Self::Output => "output",
            Self::Changes => "changes",
            Self::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "opened" => Self::Opened,
            "received" => Self::Received,
            "sent" => Self::Sent,
            "taken" => Self::Taken,
            "moved" => Self::Moved,
            "state" => Self::State,
            "prompt" => Self::Prompt,
            "setup" => Self::Setup,
            "thought" => Self::Thought,
            "action" => Self::Action,
            "result" => Self::Result,
            "output" => Self::Output,
            "changes" => Self::Changes,
            "failed" => Self::Failed,
            other => {
                return Err(Error::data(
                    "journal kind",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }

    #[must_use]
    pub fn of_transition(next: UnitState) -> Self {
        if next == UnitState::Stalled {
            Self::Failed
        } else {
            Self::State
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    Prompt,
    Setup,
    Thought,
    Action,
    Result,
    Output,
    Changes,
}

impl Note {
    #[must_use]
    pub fn kind(self) -> Kind {
        match self {
            Self::Prompt => Kind::Prompt,
            Self::Setup => Kind::Setup,
            Self::Thought => Kind::Thought,
            Self::Action => Kind::Action,
            Self::Result => Kind::Result,
            Self::Output => Kind::Output,
            Self::Changes => Kind::Changes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("text is required")]
    Missing,
    #[error("text is longer than {MAX_TEXT} bytes")]
    TooLong,
}

pub fn check_text(text: &str) -> std::result::Result<(), TextError> {
    if text.trim().is_empty() {
        return Err(TextError::Missing);
    }
    if text.len() > MAX_TEXT {
        return Err(TextError::TooLong);
    }
    Ok(())
}

fn state_or_empty<S: Serializer>(
    state: &Option<UnitState>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(state.map_or("", UnitState::as_str))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    pub id: String,
    pub unit_id: String,
    pub at: DateTime<Utc>,
    pub kind: Kind,
    pub actor: String,
    pub factory_id: String,
    pub line_id: String,
    pub node_id: String,
    pub from_line_id: String,
    #[serde(serialize_with = "state_or_empty")]
    pub from_state: Option<UnitState>,
    #[serde(serialize_with = "state_or_empty")]
    pub to_state: Option<UnitState>,
    pub text: String,
    pub usage: Option<Usage>,
}

impl Record {
    #[must_use]
    pub fn about(unit: &Unit, kind: Kind, actor: &str, text: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            unit_id: unit.id.clone(),
            at: Utc::now(),
            kind,
            actor: actor.to_owned(),
            factory_id: unit.factory_id.clone(),
            line_id: unit.line_id.clone(),
            node_id: unit.node_id.clone(),
            from_line_id: String::new(),
            from_state: None,
            to_state: unit.state,
            text: text.to_owned(),
            usage: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttachmentInfo {
    pub id: String,
    pub unit_id: String,
    pub name: String,
    pub media_type: String,
    pub size: i64,
    pub at: DateTime<Utc>,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait UnitJournal: Send + Sync {
    async fn receive_request(
        &self,
        unit: &Unit,
        actor: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<()>;

    async fn list_attachments(&self, unit_id: &str) -> Result<Vec<AttachmentInfo>>;

    async fn get_attachment(&self, unit_id: &str, id: &str) -> Result<Option<Attachment>>;

    async fn list_journal(&self, unit_id: &str) -> Result<Vec<Record>>;

    async fn advance_unit(&self, id: &str, line_id: &str, actor: &str) -> Result<Move>;

    async fn transition_unit(
        &self,
        id: &str,
        actor: &str,
        next: UnitState,
        reason: &str,
    ) -> Result<Move>;

    async fn note_unit(
        &self,
        id: &str,
        actor: &str,
        note: Note,
        text: &str,
    ) -> Result<Option<Record>>;

    async fn meter_record(&self, record_id: &str, usage: Usage) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case(Kind::Opened, "opened")]
    #[case(Kind::Received, "received")]
    #[case(Kind::Sent, "sent")]
    #[case(Kind::Taken, "taken")]
    #[case(Kind::Moved, "moved")]
    #[case(Kind::State, "state")]
    #[case(Kind::Prompt, "prompt")]
    #[case(Kind::Setup, "setup")]
    #[case(Kind::Thought, "thought")]
    #[case(Kind::Output, "output")]
    #[case(Kind::Action, "action")]
    #[case(Kind::Result, "result")]
    #[case(Kind::Changes, "changes")]
    #[case(Kind::Failed, "failed")]
    fn a_kind_round_trips_its_name(#[case] kind: Kind, #[case] name: &str) {
        assert_eq!(kind.as_str(), name);
        assert_eq!(Kind::parse(name).unwrap(), kind);
        assert_eq!(serde_json::to_value(kind).unwrap(), name);
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        assert!(Kind::parse("thinking").is_err());
    }

    #[rstest]
    #[case(UnitState::Stalled, Kind::Failed)]
    #[case(UnitState::Waiting, Kind::State)]
    #[case(UnitState::Done, Kind::State)]
    #[case(UnitState::Rejected, Kind::State)]
    #[case(UnitState::InProgress, Kind::State)]
    fn only_a_stall_is_a_failure(#[case] next: UnitState, #[case] kind: Kind) {
        assert_eq!(Kind::of_transition(next), kind);
    }

    #[rstest]
    #[case(Note::Prompt, Kind::Prompt)]
    #[case(Note::Setup, Kind::Setup)]
    #[case(Note::Thought, Kind::Thought)]
    #[case(Note::Action, Kind::Action)]
    #[case(Note::Result, Kind::Result)]
    #[case(Note::Output, Kind::Output)]
    #[case(Note::Changes, Kind::Changes)]
    fn a_note_is_written_as_its_kind(#[case] note: Note, #[case] kind: Kind) {
        assert_eq!(note.kind(), kind);
    }

    #[rstest]
    #[case("", Err(TextError::Missing))]
    #[case("  \n ", Err(TextError::Missing))]
    #[case("a thought", Ok(()))]
    fn a_text_is_required(
        #[case] text: &str,
        #[case] expected: std::result::Result<(), TextError>,
    ) {
        assert_eq!(check_text(text), expected);
    }

    #[test]
    fn a_text_is_kept_whole_up_to_the_limit_and_never_cut() {
        assert_eq!(check_text(&"x".repeat(MAX_TEXT)), Ok(()));
        assert_eq!(
            check_text(&"x".repeat(MAX_TEXT + 1)),
            Err(TextError::TooLong)
        );
    }
}
