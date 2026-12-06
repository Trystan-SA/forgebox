use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Workbench,
    Factory,
}

impl Place {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workbench => "workbench",
            Self::Factory => "factory",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "workbench" => Self::Workbench,
            "factory" => Self::Factory,
            other => {
                return Err(Error::data("place", format!("unknown value {other:?}")));
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitState {
    InProgress,
    Waiting,
    Stalled,
    Rejected,
    Done,
}

impl UnitState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Waiting => "waiting",
            Self::Stalled => "stalled",
            Self::Rejected => "rejected",
            Self::Done => "done",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "in_progress" => Self::InProgress,
            "waiting" => Self::Waiting,
            "stalled" => Self::Stalled,
            "rejected" => Self::Rejected,
            "done" => Self::Done,
            other => {
                return Err(Error::data(
                    "unit state",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }

    pub(crate) fn parse_stored(raw: &str) -> Result<Option<Self>> {
        if raw.is_empty() {
            Ok(None)
        } else {
            Self::parse(raw).map(Some)
        }
    }

    #[must_use]
    pub fn can_be_taken(self) -> bool {
        matches!(self, Self::Stalled | Self::Rejected | Self::Waiting)
    }

    #[must_use]
    pub fn can_be_rejected(self) -> bool {
        matches!(self, Self::InProgress)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Take,
    Send,
}

impl Direction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Send => "send",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "take" => Self::Take,
            "send" => Self::Send,
            other => {
                return Err(Error::data("direction", format!("unknown value {other:?}")));
            }
        })
    }
}

fn state_or_empty<S: Serializer>(
    state: &Option<UnitState>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(state.map_or("", UnitState::as_str))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unit {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub request: String,
    pub branch: String,
    pub place: Place,
    pub holder: String,
    pub factory_id: String,
    pub line_id: String,
    pub node_id: String,
    #[serde(serialize_with = "state_or_empty")]
    pub state: Option<UnitState>,
    pub reason: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Unit {
    #[must_use]
    pub fn on_workbench_of(&self, user_id: &str) -> bool {
        self.place == Place::Workbench && self.holder == user_id
    }

    #[must_use]
    pub fn visible_to(&self, user_id: &str) -> bool {
        self.place == Place::Factory || self.holder == user_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handoff {
    pub id: String,
    pub unit_id: String,
    pub direction: Direction,
    pub user_id: String,
    pub at: DateTime<Utc>,
    pub factory_id: String,
    pub line_id: String,
    pub node_id: String,
    #[serde(serialize_with = "state_or_empty")]
    pub state: Option<UnitState>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitFilter {
    pub holder: String,
    pub project_id: Option<String>,
    pub place: Option<Place>,
    pub factory_id: Option<String>,
}

impl UnitFilter {
    #[must_use]
    pub fn keeps(&self, unit: &Unit) -> bool {
        if !unit.visible_to(&self.holder) {
            return false;
        }
        if self
            .project_id
            .as_ref()
            .is_some_and(|id| &unit.project_id != id)
        {
            return false;
        }
        if self.place.is_some_and(|place| place != unit.place) {
            return false;
        }
        self.factory_id
            .as_ref()
            .is_none_or(|id| unit.place == Place::Factory && &unit.factory_id == id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub title: Option<String>,
    pub request: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Move {
    Moved(Unit),
    Missing,
    Refused(Unit),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub automation_id: String,
    pub name: String,
    pub skills: Vec<crate::skill::Ref>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Factory {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub lines: Vec<Line>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Factory {
    #[must_use]
    pub fn has_line(&self, automation_id: &str) -> bool {
        self.lines
            .iter()
            .any(|line| line.automation_id == automation_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    Missing,
    InUse,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait UnitStore: Send + Sync {
    async fn create_unit(&self, unit: &Unit) -> Result<()>;

    async fn get_unit(&self, id: &str) -> Result<Option<Unit>>;

    async fn list_units(&self, filter: &UnitFilter) -> Result<Vec<Unit>>;

    async fn edit_unit(&self, id: &str, holder: &str, edit: &Edit) -> Result<Move>;

    async fn take_unit(&self, id: &str, user_id: &str) -> Result<Move>;

    async fn send_unit(
        &self,
        id: &str,
        user_id: &str,
        factory_id: &str,
        line_id: &str,
    ) -> Result<Move>;

    async fn reject_unit(&self, id: &str, reason: &str) -> Result<Move>;

    async fn list_handoffs(&self, unit_id: &str) -> Result<Vec<Handoff>>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait FactoryStore: Send + Sync {
    async fn create_factory(&self, factory: &Factory) -> Result<()>;

    async fn get_factory(&self, id: &str) -> Result<Option<Factory>>;

    async fn list_factories<'a>(&self, project_id: Option<&'a str>) -> Result<Vec<Factory>>;

    async fn delete_factory(&self, id: &str) -> Result<Removal>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn unit(place: Place, holder: &str, factory_id: &str, state: Option<UnitState>) -> Unit {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        Unit {
            id: "u1".into(),
            project_id: "p1".into(),
            title: "Fix checkout".into(),
            request: String::new(),
            branch: String::new(),
            place,
            holder: holder.into(),
            factory_id: factory_id.into(),
            line_id: String::new(),
            node_id: String::new(),
            state,
            reason: String::new(),
            created_by: "ana".into(),
            created_at: at,
            updated_at: at,
        }
    }

    #[rstest]
    #[case(Place::Workbench, "workbench")]
    #[case(Place::Factory, "factory")]
    fn place_round_trips(#[case] place: Place, #[case] raw: &str) {
        assert_eq!(place.as_str(), raw);
        assert_eq!(Place::parse(raw).unwrap(), place);
        assert_eq!(serde_json::to_value(place).unwrap(), json!(raw));
    }

    #[rstest]
    #[case(UnitState::InProgress, "in_progress", false, true)]
    #[case(UnitState::Waiting, "waiting", true, false)]
    #[case(UnitState::Stalled, "stalled", true, false)]
    #[case(UnitState::Rejected, "rejected", true, false)]
    #[case(UnitState::Done, "done", false, false)]
    fn state_round_trips_and_carries_the_move_rules(
        #[case] state: UnitState,
        #[case] raw: &str,
        #[case] taken: bool,
        #[case] rejected: bool,
    ) {
        assert_eq!(state.as_str(), raw);
        assert_eq!(UnitState::parse(raw).unwrap(), state);
        assert_eq!(UnitState::parse_stored(raw).unwrap(), Some(state));
        assert_eq!(serde_json::to_value(state).unwrap(), json!(raw));
        assert_eq!(state.can_be_taken(), taken);
        assert_eq!(state.can_be_rejected(), rejected);
    }

    #[rstest]
    #[case(Direction::Take, "take")]
    #[case(Direction::Send, "send")]
    fn direction_round_trips(#[case] direction: Direction, #[case] raw: &str) {
        assert_eq!(direction.as_str(), raw);
        assert_eq!(Direction::parse(raw).unwrap(), direction);
        assert_eq!(serde_json::to_value(direction).unwrap(), json!(raw));
    }

    #[test]
    fn unknown_values_are_rejected() {
        assert!(Place::parse("bench").is_err());
        assert!(UnitState::parse("running").is_err());
        assert!(UnitState::parse("").is_err());
        assert!(Direction::parse("give").is_err());
        assert_eq!(UnitState::parse_stored("").unwrap(), None);
    }

    #[test]
    fn a_unit_on_a_workbench_serializes_an_empty_state() {
        let value = serde_json::to_value(unit(Place::Workbench, "ana", "", None)).unwrap();
        assert_eq!(value["place"], "workbench");
        assert_eq!(value["project_id"], "p1");
        assert_eq!(value["state"], "");
        assert_eq!(value["holder"], "ana");
        let value =
            serde_json::to_value(unit(Place::Factory, "", "f1", Some(UnitState::InProgress)))
                .unwrap();
        assert_eq!(value["state"], "in_progress");
    }

    #[rstest]
    #[case(Place::Workbench, "ana", "ana", true, true)]
    #[case(Place::Workbench, "ana", "bob", false, false)]
    #[case(Place::Factory, "", "ana", false, true)]
    fn visibility_follows_the_place(
        #[case] place: Place,
        #[case] holder: &str,
        #[case] viewer: &str,
        #[case] on_workbench: bool,
        #[case] visible: bool,
    ) {
        let unit = unit(place, holder, "", None);
        assert_eq!(unit.on_workbench_of(viewer), on_workbench);
        assert_eq!(unit.visible_to(viewer), visible);
    }

    #[rstest]
    #[case(None, None, None, Place::Workbench, "ana", "", true)]
    #[case(None, None, None, Place::Workbench, "bob", "", false)]
    #[case(None, None, None, Place::Factory, "", "f1", true)]
    #[case(None, Some(Place::Workbench), None, Place::Factory, "", "f1", false)]
    #[case(None, Some(Place::Factory), None, Place::Workbench, "ana", "", false)]
    #[case(None, None, Some("f1"), Place::Factory, "", "f1", true)]
    #[case(None, None, Some("f1"), Place::Factory, "", "f2", false)]
    #[case(None, None, Some("f1"), Place::Workbench, "ana", "", false)]
    #[case(Some("p1"), None, None, Place::Workbench, "ana", "", true)]
    #[case(Some("p1"), None, None, Place::Factory, "", "f1", true)]
    #[case(Some("p2"), None, None, Place::Workbench, "ana", "", false)]
    #[case(Some("p2"), None, None, Place::Factory, "", "f1", false)]
    #[case(Some("p1"), None, None, Place::Workbench, "bob", "", false)]
    fn filter_keeps_the_callers_workbench_and_the_factories(
        #[case] project_id: Option<&str>,
        #[case] place: Option<Place>,
        #[case] factory_id: Option<&str>,
        #[case] unit_place: Place,
        #[case] holder: &str,
        #[case] unit_factory: &str,
        #[case] kept: bool,
    ) {
        let filter = UnitFilter {
            holder: "ana".into(),
            project_id: project_id.map(str::to_owned),
            place,
            factory_id: factory_id.map(str::to_owned),
        };
        let unit = unit(unit_place, holder, unit_factory, None);
        assert_eq!(filter.keeps(&unit), kept);
    }

    #[test]
    fn a_factory_knows_its_lines() {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let factory = Factory {
            id: "f1".into(),
            project_id: "p1".into(),
            name: "Product".into(),
            lines: vec![Line {
                automation_id: "a1".into(),
                name: "Review".into(),
                skills: vec![],
            }],
            created_by: "ana".into(),
            created_at: at,
            updated_at: at,
        };
        assert!(factory.has_line("a1"));
        assert!(!factory.has_line("a2"));
    }
}
