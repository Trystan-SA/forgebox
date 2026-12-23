use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::unit_journal::Usage;
use crate::unit_run::{RunStatus, UnitRun};

pub const CLAUDE_PROVIDER: &str = "claude";
pub const MAX_ADVICE: usize = 12;

macro_rules! closed_set {
    ($name:ident, $what:literal, $($variant:ident => $text:literal),+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            pub fn parse(raw: &str) -> Result<Self> {
                match raw {
                    $($text => Ok(Self::$variant),)+
                    other => Err(Error::data($what, format!("unknown value {other:?}"))),
                }
            }
        }
    };
}

closed_set!(Axis, "advice axis", Speed => "speed", Cost => "cost",
    HumanIntervention => "human_intervention", Quality => "quality");
closed_set!(AdviceTarget, "advice target", Request => "request", Factory => "factory",
    People => "people");
closed_set!(DiagnosisStatus, "diagnosis status", Running => "running", Succeeded => "succeeded",
    Failed => "failed");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    pub axis: Axis,
    pub target: AdviceTarget,
    #[serde(default)]
    pub subject: String,
    pub title: String,
    pub evidence: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    pub summary: String,
    pub advice: Vec<Advice>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnalysisError {
    #[error("the answer holds no diagnosis (a JSON object with an advice list)")]
    Missing,
    #[error("the diagnosis lacks a summary")]
    NoSummary,
    #[error("the diagnosis holds {0} advices, more than {MAX_ADVICE}")]
    TooMany(usize),
    #[error("advice {0} cannot be read: {1}")]
    Unreadable(usize, String),
    #[error("advice {0} lacks a {1}")]
    Lacks(usize, &'static str),
}

impl Analysis {
    pub fn parse(answer: &str) -> std::result::Result<Self, AnalysisError> {
        let found = last_with_advice(answer).ok_or(AnalysisError::Missing)?;
        let summary = text_of(&found, "summary");
        if summary.is_empty() {
            return Err(AnalysisError::NoSummary);
        }
        let listed = found["advice"].as_array().ok_or(AnalysisError::Missing)?;
        if listed.len() > MAX_ADVICE {
            return Err(AnalysisError::TooMany(listed.len()));
        }
        let advice = listed
            .iter()
            .enumerate()
            .map(|(at, value)| Advice::read(at + 1, value))
            .collect::<std::result::Result<_, _>>()?;
        Ok(Self {
            summary: summary.to_owned(),
            advice,
        })
    }
}

impl Advice {
    fn read(number: usize, value: &Value) -> std::result::Result<Self, AnalysisError> {
        let mut advice = Self::deserialize(value)
            .map_err(|err| AnalysisError::Unreadable(number, err.to_string()))?;
        for (field, text) in [
            ("title", &mut advice.title),
            ("evidence", &mut advice.evidence),
            ("action", &mut advice.action),
        ] {
            *text = text.trim().to_owned();
            if text.is_empty() {
                return Err(AnalysisError::Lacks(number, field));
            }
        }
        advice.subject = advice.subject.trim().to_owned();
        Ok(advice)
    }
}

fn text_of<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default().trim()
}

fn last_with_advice(answer: &str) -> Option<Value> {
    let mut last = None;
    let mut from = 0;
    while let Some(at) = answer[from..].find('{').map(|at| at + from) {
        let mut values = serde_json::Deserializer::from_str(&answer[at..]).into_iter::<Value>();
        match values.next() {
            Some(Ok(value)) if value.get("advice").is_some() => {
                from = at + values.byte_offset();
                last = Some(value);
            }
            _ => from = at + 1,
        }
    }
    last
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Examiner {
    Claude,
    Configured(String),
}

impl Examiner {
    #[must_use]
    pub fn parse(provider: &str) -> Option<Self> {
        match provider.trim() {
            "" => None,
            CLAUDE_PROVIDER => Some(Self::Claude),
            name => Some(Self::Configured(name.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotDiagnosable {
    #[error("no run has ended yet")]
    NoEndedRun,
}

pub fn diagnosable(runs: &[UnitRun]) -> std::result::Result<(), NotDiagnosable> {
    if runs.iter().any(|run| run.status != RunStatus::Running) {
        Ok(())
    } else {
        Err(NotDiagnosable::NoEndedRun)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnosis {
    pub id: String,
    pub unit_id: String,
    pub provider: String,
    pub model: String,
    pub status: DiagnosisStatus,
    pub requested_by: String,
    pub summary: String,
    pub advice: Vec<Advice>,
    pub error: String,
    #[serde(flatten)]
    pub usage: Usage,
    pub cost_usd: Option<f64>,
    pub created_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

impl Diagnosis {
    #[must_use]
    pub fn asked(unit_id: &str, provider: &str, model: &str, requested_by: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            unit_id: unit_id.to_owned(),
            provider: provider.to_owned(),
            model: model.to_owned(),
            status: DiagnosisStatus::Running,
            requested_by: requested_by.to_owned(),
            summary: String::new(),
            advice: Vec::new(),
            error: String::new(),
            usage: Usage::default(),
            cost_usd: None,
            created_at: Utc::now(),
            ended_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosisEnd {
    pub outcome: std::result::Result<Analysis, String>,
    pub usage: Usage,
    pub cost_usd: Option<f64>,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Diagnoses: Send + Sync {
    async fn open_diagnosis(&self, diagnosis: &Diagnosis) -> Result<bool>;

    async fn claim_diagnosis(&self) -> Result<Option<Diagnosis>>;

    async fn end_diagnosis(&self, id: &str, end: &DiagnosisEnd) -> Result<()>;

    async fn lose_diagnoses(&self, taken_secs: i64, error: &str) -> Result<u64>;

    async fn list_diagnoses(&self, unit_id: &str) -> Result<Vec<Diagnosis>>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn one(axis: &str, target: &str, title: &str) -> String {
        format!(
            r#"{{"axis":"{axis}","target":"{target}","title":"{title}","evidence":"e","action":"a"}}"#
        )
    }

    fn answer(advice: &[String]) -> String {
        format!(r#"{{"summary":"s","advice":[{}]}}"#, advice.join(","))
    }

    #[test]
    fn the_last_object_with_advice_is_read_from_the_prose_around_it() {
        let said = format!(
            "Draft {{\"summary\":\"old\",\"advice\":[]}}\nFinal:\n```json\n{}\n```\n",
            answer(&[one("cost", "factory", "Use Haiku")])
        );
        let analysis = Analysis::parse(&said).unwrap();
        assert_eq!(analysis.summary, "s");
        assert_eq!(analysis.advice.len(), 1);
        assert_eq!(analysis.advice[0].axis, Axis::Cost);
        assert_eq!(analysis.advice[0].target, AdviceTarget::Factory);
        assert_eq!(analysis.advice[0].subject, "");
        assert_eq!(analysis.advice[0].title, "Use Haiku");
    }

    #[test]
    fn nothing_to_improve_is_a_diagnosis() {
        assert!(Analysis::parse(&answer(&[])).unwrap().advice.is_empty());
    }

    #[rstest]
    #[case("no json at all".to_owned(), "holds no diagnosis")]
    #[case(r#"{"advice":[]}"#.to_owned(), "lacks a summary")]
    #[case(answer(&[one("fun", "factory", "t")]), "advice 1 cannot be read")]
    #[case(answer(&[one("cost", "nobody", "t")]), "advice 1 cannot be read")]
    #[case(answer(&[one("cost", "factory", "t"), one("cost", "factory", " ")]), "advice 2 lacks a title")]
    #[case(answer(&vec![one("cost", "factory", "t"); 13]), "13 advices, more than 12")]
    fn a_diagnosis_is_read_whole_or_not_at_all(#[case] said: String, #[case] why: &str) {
        let err = Analysis::parse(&said).unwrap_err().to_string();
        assert!(err.contains(why), "{err}");
    }

    #[rstest]
    #[case("claude", Some(Examiner::Claude))]
    #[case(" OpenAI ", Some(Examiner::Configured("OpenAI".into())))]
    #[case("  ", None)]
    fn a_provider_is_claude_or_a_configured_one(
        #[case] raw: &str,
        #[case] expected: Option<Examiner>,
    ) {
        assert_eq!(Examiner::parse(raw), expected);
    }

    fn run(status: RunStatus) -> UnitRun {
        UnitRun {
            id: "r".into(),
            unit_id: "u".into(),
            factory_id: "f".into(),
            line_id: "l".into(),
            line_name: "Coder".into(),
            exit_id: String::new(),
            model: String::new(),
            status,
            paused: false,
            activity: String::new(),
            sandbox_id: String::new(),
            given: crate::unit_run::Given::default(),
            meter: fb_workbench::Meter::default(),
            error: String::new(),
            started_at: Utc::now(),
            ended_at: None,
        }
    }

    #[rstest]
    #[case(&[], false)]
    #[case(&[RunStatus::Running], false)]
    #[case(&[RunStatus::Failed], true)]
    #[case(&[RunStatus::Stopped], true)]
    #[case(&[RunStatus::Succeeded, RunStatus::Running], true)]
    fn a_unit_is_diagnosed_once_a_run_has_ended(
        #[case] statuses: &[RunStatus],
        #[case] allowed: bool,
    ) {
        let runs: Vec<UnitRun> = statuses.iter().map(|s| run(*s)).collect();
        assert_eq!(diagnosable(&runs).is_ok(), allowed);
    }
}
