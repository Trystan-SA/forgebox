use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_ROUTES: usize = 20;
pub const MAX_TARGETS: usize = 20;
pub const MAX_KEPT: usize = 50;
pub const MAX_ROUTE_NAME: usize = 60;
pub const MAX_WHEN: usize = 500;
pub const MAX_PATH: usize = 200;
pub const MAX_OPERAND: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Agent,
    Json,
}

impl Mode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Json => "json",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, Error> {
        match raw {
            "agent" => Ok(Self::Agent),
            "json" => Ok(Self::Json),
            other => Err(Error::UnknownMode(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Equals,
    NotEquals,
    Contains,
    Exists,
    Missing,
    Greater,
    Less,
}

impl Op {
    #[must_use]
    pub fn needs_operand(self) -> bool {
        !matches!(self, Self::Exists | Self::Missing)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub path: String,
    pub op: Op,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub name: String,
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub condition: Option<Condition>,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub keep: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("router mode must be agent or json (mode: unknown value {0:?})")]
    UnknownMode(String),
    #[error("a router has at most {MAX_ROUTES} routes")]
    TooManyRoutes,
    #[error("a route name is required")]
    RouteNameMissing,
    #[error("a route name must be at most {MAX_ROUTE_NAME} characters")]
    RouteNameTooLong,
    #[error("route name listed twice: {0}")]
    RouteNameRepeated(String),
    #[error("route {0:?} needs a condition")]
    ConditionMissing(String),
    #[error("route {0:?} has a condition, which only a json router reads")]
    ConditionNotAllowed(String),
    #[error("route {0:?} has a description, which only an agent router reads")]
    WhenNotAllowed(String),
    #[error("the description of route {0:?} must be at most {MAX_WHEN} characters")]
    WhenTooLong(String),
    #[error("path {0:?} is not a valid path")]
    BadPath(String),
    #[error("path {0:?} to keep must name object keys only")]
    KeptPathNotKeys(String),
    #[error("route {0:?} keeps at most {MAX_KEPT} paths")]
    TooManyKept(String),
    #[error("route {0:?} needs a value to compare with")]
    OperandMissing(String),
    #[error("route {0:?} compares with a number")]
    OperandNotNumber(String),
    #[error("the value of route {0:?} must be at most {MAX_OPERAND} characters")]
    OperandTooLong(String),
    #[error("route {0:?} needs a node to send to")]
    TargetMissing(String),
    #[error("a route sends to at most {MAX_TARGETS} nodes")]
    TooManyTargets,
    #[error("node listed twice in a route: {0}")]
    TargetRepeated(String),
    #[error("a route cannot send to a blank node")]
    TargetBlank,
    #[error("route is unknown: {0}")]
    UnknownRoute(String),
    #[error("an agent router chooses its routes, a json router reads the payload")]
    WrongMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Router {
    pub mode: Mode,
    pub routes: Vec<Route>,
    pub otherwise: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    pub route: String,
    pub to: Vec<String>,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Key(String),
    Index(usize),
}

fn parse_path(raw: &str) -> Result<Vec<Segment>, Error> {
    let bad = || Error::BadPath(raw.to_owned());
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_PATH {
        return Err(bad());
    }
    let body = match trimmed.strip_prefix('$') {
        Some("") => return Ok(Vec::new()),
        Some(rest) => rest.strip_prefix('.').ok_or_else(bad)?,
        None => trimmed,
    };
    let mut segments = Vec::new();
    for part in body.split('.') {
        let (key, mut rest) = match part.find('[') {
            Some(at) => (&part[..at], &part[at..]),
            None => (part, ""),
        };
        if key.is_empty() && rest.is_empty() {
            return Err(bad());
        }
        if key.contains(']') || key.chars().any(char::is_whitespace) {
            return Err(bad());
        }
        if !key.is_empty() {
            segments.push(Segment::Key(key.to_owned()));
        }
        while !rest.is_empty() {
            let close = rest.find(']').ok_or_else(bad)?;
            let index = rest[1..close].parse::<usize>().map_err(|_| bad())?;
            segments.push(Segment::Index(index));
            rest = &rest[close + 1..];
            if !rest.is_empty() && !rest.starts_with('[') {
                return Err(bad());
            }
        }
    }
    Ok(segments)
}

fn resolve<'a>(payload: &'a Value, segments: &[Segment]) -> Option<&'a Value> {
    segments
        .iter()
        .try_fold(payload, |at, segment| match segment {
            Segment::Key(key) => at.get(key.as_str()),
            Segment::Index(index) => at.get(*index),
        })
}

fn operand(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

fn same(found: &Value, wanted: &Value) -> bool {
    match (found.as_f64(), wanted.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < f64::EPSILON,
        _ => found == wanted,
    }
}

fn holds(condition: &Condition, payload: &Value) -> bool {
    let Ok(segments) = parse_path(&condition.path) else {
        return false;
    };
    let found = resolve(payload, &segments);
    let wanted = operand(&condition.value);
    match (condition.op, found) {
        (Op::Exists, found) => found.is_some(),
        (Op::Missing, found) => found.is_none(),
        (Op::Equals, Some(found)) => same(found, &wanted),
        (Op::NotEquals, Some(found)) => !same(found, &wanted),
        (Op::NotEquals, None) => true,
        (Op::Contains, Some(Value::String(text))) => {
            let needle = match &wanted {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            text.contains(&needle)
        }
        (Op::Contains, Some(Value::Array(items))) => items.iter().any(|item| same(item, &wanted)),
        (Op::Contains, Some(Value::Object(map))) => {
            matches!(&wanted, Value::String(key) if map.contains_key(key))
        }
        (Op::Greater, Some(found)) => {
            matches!((found.as_f64(), wanted.as_f64()), (Some(a), Some(b)) if a > b)
        }
        (Op::Less, Some(found)) => {
            matches!((found.as_f64(), wanted.as_f64()), (Some(a), Some(b)) if a < b)
        }
        _ => false,
    }
}

fn kept(payload: &Value, paths: &[String]) -> Value {
    if paths.is_empty() {
        return payload.clone();
    }
    let mut out = Map::new();
    for path in paths {
        let Ok(segments) = parse_path(path) else {
            continue;
        };
        let keys: Vec<&str> = segments
            .iter()
            .filter_map(|s| match s {
                Segment::Key(key) => Some(key.as_str()),
                Segment::Index(_) => None,
            })
            .collect();
        if keys.is_empty() || keys.len() != segments.len() {
            continue;
        }
        let Some(value) = resolve(payload, &segments) else {
            continue;
        };
        insert(&mut out, &keys, value.clone());
    }
    Value::Object(out)
}

fn insert(into: &mut Map<String, Value>, keys: &[&str], value: Value) {
    let Some((first, rest)) = keys.split_first() else {
        return;
    };
    if rest.is_empty() {
        into.insert((*first).to_owned(), value);
        return;
    }
    let child = into
        .entry((*first).to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(map) = child {
        insert(map, rest, value);
    }
}

fn check_path(path: &str) -> Result<(), Error> {
    parse_path(path).map(|_| ())
}

fn check_kept(path: &str) -> Result<(), Error> {
    let segments = parse_path(path)?;
    if segments.is_empty() || segments.iter().any(|s| matches!(s, Segment::Index(_))) {
        return Err(Error::KeptPathNotKeys(path.to_owned()));
    }
    Ok(())
}

fn check_targets(to: &[String]) -> Result<(), Error> {
    if to.len() > MAX_TARGETS {
        return Err(Error::TooManyTargets);
    }
    let mut seen = HashSet::new();
    for id in to {
        if id.trim().is_empty() {
            return Err(Error::TargetBlank);
        }
        if !seen.insert(id.as_str()) {
            return Err(Error::TargetRepeated(id.clone()));
        }
    }
    Ok(())
}

impl Router {
    pub fn new(mode: &str, routes: Vec<Route>, otherwise: Vec<String>) -> Result<Self, Error> {
        let mode = Mode::parse(mode.trim())?;
        if routes.len() > MAX_ROUTES {
            return Err(Error::TooManyRoutes);
        }
        let mut names = HashSet::new();
        let mut cleaned = Vec::with_capacity(routes.len());
        for mut route in routes {
            route.name = route.name.trim().to_owned();
            if route.name.is_empty() {
                return Err(Error::RouteNameMissing);
            }
            if route.name.chars().count() > MAX_ROUTE_NAME {
                return Err(Error::RouteNameTooLong);
            }
            if !names.insert(route.name.clone()) {
                return Err(Error::RouteNameRepeated(route.name));
            }
            Self::check_route(mode, &mut route)?;
            cleaned.push(route);
        }
        check_targets(&otherwise)?;
        Ok(Self {
            mode,
            routes: cleaned,
            otherwise,
        })
    }

    fn check_route(mode: Mode, route: &mut Route) -> Result<(), Error> {
        let name = route.name.clone();
        match mode {
            Mode::Json => {
                if !route.when.trim().is_empty() {
                    return Err(Error::WhenNotAllowed(name));
                }
                route.when.clear();
                let condition = route
                    .condition
                    .as_mut()
                    .ok_or_else(|| Error::ConditionMissing(name.clone()))?;
                check_path(&condition.path)?;
                condition.path = condition.path.trim().to_owned();
                if condition.value.chars().count() > MAX_OPERAND {
                    return Err(Error::OperandTooLong(name));
                }
                if condition.op.needs_operand() {
                    if condition.value.trim().is_empty() {
                        return Err(Error::OperandMissing(name));
                    }
                    if matches!(condition.op, Op::Greater | Op::Less)
                        && operand(&condition.value).as_f64().is_none()
                    {
                        return Err(Error::OperandNotNumber(name));
                    }
                } else {
                    condition.value.clear();
                }
            }
            Mode::Agent => {
                if route.condition.is_some() {
                    return Err(Error::ConditionNotAllowed(name));
                }
                route.when = route.when.trim().to_owned();
                if route.when.chars().count() > MAX_WHEN {
                    return Err(Error::WhenTooLong(name));
                }
            }
        }
        if route.keep.len() > MAX_KEPT {
            return Err(Error::TooManyKept(name));
        }
        for path in &mut route.keep {
            check_kept(path)?;
            *path = path.trim().to_owned();
        }
        if route.to.is_empty() {
            return Err(Error::TargetMissing(name));
        }
        check_targets(&route.to)
    }

    pub fn retarget(&mut self, map: impl Fn(&str) -> Option<String>) {
        let swap = |ids: &mut Vec<String>| {
            for id in ids.iter_mut() {
                if let Some(next) = map(id) {
                    *id = next;
                }
            }
        };
        for route in &mut self.routes {
            swap(&mut route.to);
        }
        swap(&mut self.otherwise);
    }

    #[must_use]
    pub fn targets(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self
            .routes
            .iter()
            .flat_map(|route| route.to.iter())
            .chain(self.otherwise.iter())
            .map(String::as_str)
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn decide(&self, payload: &Value) -> Result<Vec<Delivery>, Error> {
        if self.mode != Mode::Json {
            return Err(Error::WrongMode);
        }
        let matched: Vec<Delivery> = self
            .routes
            .iter()
            .filter(|route| {
                route
                    .condition
                    .as_ref()
                    .is_some_and(|condition| holds(condition, payload))
            })
            .map(|route| Self::delivery(route, payload))
            .collect();
        Ok(self.or_otherwise(matched, payload))
    }

    pub fn deliver(&self, chosen: &[&str], payload: &Value) -> Result<Vec<Delivery>, Error> {
        if self.mode != Mode::Agent {
            return Err(Error::WrongMode);
        }
        let mut picked = Vec::new();
        for name in chosen {
            let route = self
                .routes
                .iter()
                .find(|route| route.name == *name)
                .ok_or_else(|| Error::UnknownRoute((*name).to_owned()))?;
            if !picked.iter().any(|p: &Delivery| p.route == route.name) {
                picked.push(Self::delivery(route, payload));
            }
        }
        Ok(self.or_otherwise(picked, payload))
    }

    fn delivery(route: &Route, payload: &Value) -> Delivery {
        Delivery {
            route: route.name.clone(),
            to: route.to.clone(),
            payload: kept(payload, &route.keep),
        }
    }

    fn or_otherwise(&self, mut matched: Vec<Delivery>, payload: &Value) -> Vec<Delivery> {
        if matched.is_empty() && !self.otherwise.is_empty() {
            matched.push(Delivery {
                route: String::new(),
                to: self.otherwise.clone(),
                payload: payload.clone(),
            });
        }
        matched
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn route(name: &str, path: &str, op: Op, value: &str, to: &[&str]) -> Route {
        Route {
            name: name.into(),
            when: String::new(),
            condition: Some(Condition {
                path: path.into(),
                op,
                value: value.into(),
            }),
            to: to.iter().map(|s| (*s).to_owned()).collect(),
            keep: Vec::new(),
        }
    }

    fn json_router(routes: Vec<Route>, otherwise: &[&str]) -> Router {
        Router::new(
            "json",
            routes,
            otherwise.iter().map(|s| (*s).to_owned()).collect(),
        )
        .unwrap()
    }

    #[rstest]
    #[case("a", true)]
    #[case("$", true)]
    #[case("$.a.b", true)]
    #[case("a.b[0].c", true)]
    #[case("items[1][2]", true)]
    #[case("[0]", true)]
    #[case("", false)]
    #[case("  ", false)]
    #[case("a..b", false)]
    #[case("a.", false)]
    #[case("a[x]", false)]
    #[case("a[0", false)]
    #[case("a[0]b", false)]
    #[case("a b", false)]
    #[case("$a", false)]
    fn a_path_is_parsed_or_refused(#[case] path: &str, #[case] valid: bool) {
        assert_eq!(parse_path(path).is_ok(), valid, "{path}");
    }

    #[rstest]
    #[case("kind", Op::Equals, "bug", true)]
    #[case("kind", Op::Equals, "\"bug\"", true)]
    #[case("kind", Op::Equals, "feature", false)]
    #[case("kind", Op::NotEquals, "feature", true)]
    #[case("missing", Op::NotEquals, "x", true)]
    #[case("missing", Op::Equals, "x", false)]
    #[case("count", Op::Equals, "3", true)]
    #[case("count", Op::Equals, "3.0", true)]
    #[case("count", Op::Greater, "2", true)]
    #[case("count", Op::Greater, "3", false)]
    #[case("count", Op::Less, "4", true)]
    #[case("kind", Op::Greater, "1", false)]
    #[case("title", Op::Contains, "cart", true)]
    #[case("title", Op::Contains, "checkout", false)]
    #[case("labels", Op::Contains, "urgent", true)]
    #[case("labels", Op::Contains, "later", false)]
    #[case("meta", Op::Contains, "id", true)]
    #[case("meta", Op::Contains, "nope", false)]
    #[case("user.name", Op::Equals, "ana", true)]
    #[case("labels[1]", Op::Equals, "bug", true)]
    #[case("labels[9]", Op::Exists, "", false)]
    #[case("kind", Op::Exists, "", true)]
    #[case("nothing", Op::Exists, "", false)]
    #[case("nothing", Op::Missing, "", true)]
    #[case("kind", Op::Missing, "", false)]
    #[case("flag", Op::Equals, "true", true)]
    #[case("$.kind", Op::Equals, "bug", true)]
    #[case("$", Op::Exists, "", true)]
    fn a_condition_reads_the_payload(
        #[case] path: &str,
        #[case] op: Op,
        #[case] value: &str,
        #[case] expected: bool,
    ) {
        let payload = json!({
            "kind": "bug",
            "count": 3,
            "title": "Empty cart returns 500",
            "labels": ["urgent", "bug"],
            "meta": {"id": 7},
            "user": {"name": "ana"},
            "flag": true,
        });
        let condition = Condition {
            path: path.into(),
            op,
            value: value.into(),
        };
        assert_eq!(holds(&condition, &payload), expected);
    }

    #[test]
    fn every_route_that_matches_fires_and_each_keeps_its_own_part() {
        let mut bug = route("bug", "kind", Op::Equals, "bug", &["fix"]);
        bug.keep = vec!["title".into(), "user.name".into()];
        let urgent = route("urgent", "labels", Op::Contains, "urgent", &["page", "fix"]);
        let router = json_router(
            vec![
                bug,
                urgent,
                route("idea", "kind", Op::Equals, "idea", &["plan"]),
            ],
            &["inbox"],
        );
        let payload = json!({
            "kind": "bug",
            "title": "Cart",
            "labels": ["urgent"],
            "user": {"name": "ana", "email": "a@b.c"},
            "secret": "token",
        });
        let out = router.decide(&payload).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].route, "bug");
        assert_eq!(out[0].to, ["fix"]);
        assert_eq!(
            out[0].payload,
            json!({"title": "Cart", "user": {"name": "ana"}})
        );
        assert_eq!(out[1].route, "urgent");
        assert_eq!(out[1].to, ["page", "fix"]);
        assert_eq!(out[1].payload, payload);
    }

    #[test]
    fn nothing_matching_goes_to_otherwise_whole_or_nowhere() {
        let routes = vec![route("bug", "kind", Op::Equals, "bug", &["fix"])];
        let payload = json!({"kind": "idea"});
        let out = json_router(routes.clone(), &["inbox"])
            .decide(&payload)
            .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].route, "");
        assert_eq!(out[0].to, ["inbox"]);
        assert_eq!(out[0].payload, payload);
        assert!(
            json_router(routes, &[])
                .decide(&payload)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_kept_path_that_is_absent_is_left_out_and_nothing_kept_gives_an_empty_object() {
        let mut only = route("all", "kind", Op::Exists, "", &["a"]);
        only.keep = vec!["title".into(), "nope".into(), "deep.er".into()];
        let out = json_router(vec![only], &[])
            .decide(&json!({"kind": 1, "title": "t", "deep": {"er": 2, "x": 3}}))
            .unwrap();
        assert_eq!(out[0].payload, json!({"title": "t", "deep": {"er": 2}}));

        let mut none = route("all", "kind", Op::Exists, "", &["a"]);
        none.keep = vec!["nope".into()];
        let out = json_router(vec![none], &[])
            .decide(&json!({"kind": 1}))
            .unwrap();
        assert_eq!(out[0].payload, json!({}));
    }

    #[test]
    fn an_agent_router_delivers_the_routes_the_agent_chose() {
        let mut review = Route {
            name: "review".into(),
            when: "the change needs a human look".into(),
            to: vec!["human".into()],
            keep: vec!["diff".into()],
            ..Route::default()
        };
        review.keep.push("title".into());
        let ship = Route {
            name: "ship".into(),
            to: vec!["merge".into()],
            ..Route::default()
        };
        let router = Router::new("agent", vec![review, ship], vec!["inbox".into()]).unwrap();
        let payload = json!({"diff": "+1", "title": "t", "secret": "s"});

        let out = router
            .deliver(&["review", "ship", "review"], &payload)
            .unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].payload, json!({"diff": "+1", "title": "t"}));
        assert_eq!(out[1].payload, payload);
        assert_eq!(router.deliver(&[], &payload).unwrap()[0].to, ["inbox"]);
        assert_eq!(
            router.deliver(&["nope"], &payload),
            Err(Error::UnknownRoute("nope".into()))
        );
        assert_eq!(router.decide(&payload), Err(Error::WrongMode));
    }

    #[test]
    fn a_json_router_cannot_be_given_a_choice() {
        let router = json_router(vec![], &[]);
        assert_eq!(router.deliver(&["x"], &json!({})), Err(Error::WrongMode));
    }

    fn agent_route(name: &str) -> Route {
        Route {
            name: name.into(),
            to: vec!["a".into()],
            ..Route::default()
        }
    }

    #[rstest]
    #[case::unknown_mode("both", vec![], Error::UnknownMode("both".into()))]
    #[case::too_many("json", (0..21).map(|i| route(&format!("r{i}"), "a", Op::Exists, "", &["x"])).collect(), Error::TooManyRoutes)]
    #[case::no_name("json", vec![route(" ", "a", Op::Exists, "", &["x"])], Error::RouteNameMissing)]
    #[case::long_name("json", vec![route(&"n".repeat(61), "a", Op::Exists, "", &["x"])], Error::RouteNameTooLong)]
    #[case::repeated("json", vec![route("r", "a", Op::Exists, "", &["x"]), route("r", "b", Op::Exists, "", &["x"])], Error::RouteNameRepeated("r".into()))]
    #[case::no_condition("json", vec![Route { name: "r".into(), to: vec!["x".into()], ..Route::default() }], Error::ConditionMissing("r".into()))]
    #[case::bad_path("json", vec![route("r", "a..b", Op::Exists, "", &["x"])], Error::BadPath("a..b".into()))]
    #[case::no_operand("json", vec![route("r", "a", Op::Equals, " ", &["x"])], Error::OperandMissing("r".into()))]
    #[case::not_a_number("json", vec![route("r", "a", Op::Greater, "many", &["x"])], Error::OperandNotNumber("r".into()))]
    #[case::long_operand("json", vec![route("r", "a", Op::Equals, &"v".repeat(501), &["x"])], Error::OperandTooLong("r".into()))]
    #[case::no_target("json", vec![route("r", "a", Op::Exists, "", &[])], Error::TargetMissing("r".into()))]
    #[case::repeated_target("json", vec![route("r", "a", Op::Exists, "", &["x", "x"])], Error::TargetRepeated("x".into()))]
    #[case::when_in_json("json", vec![Route { when: "why".into(), ..route("r", "a", Op::Exists, "", &["x"]) }], Error::WhenNotAllowed("r".into()))]
    #[case::condition_in_agent("agent", vec![route("r", "a", Op::Exists, "", &["x"])], Error::ConditionNotAllowed("r".into()))]
    #[case::long_when("agent", vec![Route { when: "w".repeat(501), ..agent_route("r") }], Error::WhenTooLong("r".into()))]
    #[case::kept_index("agent", vec![Route { keep: vec!["a[0]".into()], ..agent_route("r") }], Error::KeptPathNotKeys("a[0]".into()))]
    #[case::kept_root("agent", vec![Route { keep: vec!["$".into()], ..agent_route("r") }], Error::KeptPathNotKeys("$".into()))]
    #[case::kept_bad("agent", vec![Route { keep: vec!["a..b".into()], ..agent_route("r") }], Error::BadPath("a..b".into()))]
    #[case::too_many_kept("agent", vec![Route { keep: (0..51).map(|i| format!("k{i}")).collect(), ..agent_route("r") }], Error::TooManyKept("r".into()))]
    #[case::blank_target("agent", vec![Route { to: vec![" ".into()], ..agent_route("r") }], Error::TargetBlank)]
    #[case::too_many_targets("agent", vec![Route { to: (0..21).map(|i| format!("t{i}")).collect(), ..agent_route("r") }], Error::TooManyTargets)]
    fn a_router_is_refused_when_it_breaks_a_rule(
        #[case] mode: &str,
        #[case] routes: Vec<Route>,
        #[case] error: Error,
    ) {
        assert_eq!(Router::new(mode, routes, vec![]), Err(error));
    }

    #[test]
    fn otherwise_is_checked_for_repeats() {
        assert_eq!(
            Router::new("json", vec![], vec!["a".into(), "a".into()]),
            Err(Error::TargetRepeated("a".into()))
        );
    }

    #[test]
    fn a_router_is_cleaned_and_lists_its_targets_once() {
        let mut r = route(" bug ", " $.kind ", Op::Exists, "ignored", &["b", "a"]);
        r.keep = vec![" title ".into()];
        let router = Router::new(" json ", vec![r], vec!["a".into(), "c".into()]).unwrap();
        let route = &router.routes[0];
        assert_eq!(route.name, "bug");
        let condition = route.condition.as_ref().unwrap();
        assert_eq!(condition.path, "$.kind");
        assert_eq!(condition.value, "");
        assert_eq!(route.keep, ["title"]);
        assert_eq!(router.targets(), ["a", "b", "c"]);
    }

    #[test]
    fn retargeting_follows_renamed_nodes() {
        let mut router = json_router(
            vec![route("r", "a", Op::Exists, "", &["new:1", "keep"])],
            &["new:1"],
        );
        router.retarget(|id| (id == "new:1").then(|| "uuid-1".to_owned()));
        assert_eq!(router.routes[0].to, ["uuid-1", "keep"]);
        assert_eq!(router.otherwise, ["uuid-1"]);
    }

    #[test]
    fn a_router_round_trips_through_json() {
        let router = json_router(vec![route("r", "a", Op::Greater, "2", &["x"])], &["y"]);
        let text = serde_json::to_string(&router.routes).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<Route>>(&text).unwrap(),
            router.routes
        );
        assert_eq!(Mode::parse(router.mode.as_str()).unwrap(), Mode::Json);
    }
}
