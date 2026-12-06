use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::error::{Error, Result};
use crate::work::Removal;

pub const NAME_MAX: usize = 64;
pub const DESCRIPTION_MAX: usize = 1024;
pub const INSTRUCTIONS_MAX: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error(
        "invalid skill name: use lowercase letters, digits and single dashes, up to 64 characters"
    )]
    Name,
    #[error("description is required")]
    DescriptionMissing,
    #[error("description is longer than 1024 characters")]
    DescriptionTooLong,
    #[error("instructions are required")]
    InstructionsMissing,
    #[error("instructions are longer than 20000 characters")]
    InstructionsTooLong,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Name(String);

impl Name {
    pub fn parse(raw: &str) -> std::result::Result<Self, RuleError> {
        let name = raw.trim();
        let valid = !name.is_empty()
            && name.chars().count() <= NAME_MAX
            && !name.starts_with('-')
            && !name.ends_with('-')
            && !name.contains("--")
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(RuleError::Name)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub fn description(raw: &str) -> std::result::Result<String, RuleError> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(RuleError::DescriptionMissing);
    }
    if text.chars().count() > DESCRIPTION_MAX {
        return Err(RuleError::DescriptionTooLong);
    }
    Ok(text.to_owned())
}

pub fn instructions(raw: &str) -> std::result::Result<String, RuleError> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(RuleError::InstructionsMissing);
    }
    if text.chars().count() > INSTRUCTIONS_MAX {
        return Err(RuleError::InstructionsTooLong);
    }
    Ok(text.to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Personal,
    Project,
}

impl Scope {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Project => "project",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "personal" => Self::Personal,
            "project" => Self::Project,
            other => return Err(Error::data("scope", format!("unknown value {other:?}"))),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub scope: Scope,
    pub owner: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    pub name: Name,
    pub description: String,
    pub instructions: String,
}

impl Fields {
    pub fn parse(
        name: &str,
        description_text: &str,
        instructions_text: &str,
    ) -> std::result::Result<Self, RuleError> {
        Ok(Self {
            name: Name::parse(name)?,
            description: description(description_text)?,
            instructions: instructions(instructions_text)?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rewrite {
    pub name: Option<Name>,
    pub description: Option<String>,
    pub instructions: Option<String>,
}

impl Rewrite {
    pub fn parse(
        name: Option<&str>,
        description_text: Option<&str>,
        instructions_text: Option<&str>,
    ) -> std::result::Result<Self, RuleError> {
        Ok(Self {
            name: name.map(Name::parse).transpose()?,
            description: description_text.map(description).transpose()?,
            instructions: instructions_text.map(instructions).transpose()?,
        })
    }
}

impl Skill {
    #[must_use]
    pub fn draft(
        id: String,
        project_id: String,
        fields: Fields,
        scope: Scope,
        user_id: &str,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            project_id,
            name: fields.name.0,
            description: fields.description,
            instructions: fields.instructions,
            scope,
            owner: match scope {
                Scope::Personal => user_id.to_owned(),
                Scope::Project => String::new(),
            },
            created_by: user_id.to_owned(),
            created_at: now,
            updated_at: now,
        }
    }

    #[must_use]
    pub fn visible_to(&self, user_id: &str) -> bool {
        self.scope == Scope::Project || self.owner == user_id
    }

    #[must_use]
    pub fn markdown(&self) -> String {
        let quoted = serde_json::to_string(&self.description).unwrap_or_else(|_| "\"\"".into());
        format!(
            "---\nname: {}\ndescription: {quoted}\n---\n\n{}\n",
            self.name, self.instructions
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ref {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Use {
    pub factory_id: String,
    pub factory_name: String,
    pub automation_id: String,
    pub line_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Saved(Skill),
    NameTaken,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shift {
    Shifted(Skill),
    NameTaken,
    Refused(Skill),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attach {
    Set,
    Missing,
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loadable {
    pub skills: Vec<Skill>,
    pub skipped: Vec<Skipped>,
}

#[must_use]
pub fn loadable(candidates: Vec<Skill>, disabled: &[String]) -> Loadable {
    let off: HashSet<&str> = disabled.iter().map(String::as_str).collect();
    let project_names: HashSet<String> = candidates
        .iter()
        .filter(|skill| skill.scope == Scope::Project)
        .map(|skill| skill.name.clone())
        .collect();
    let mut out = Loadable::default();
    for skill in candidates {
        if off.contains(skill.id.as_str()) {
            continue;
        }
        if skill.scope == Scope::Personal && project_names.contains(&skill.name) {
            out.skipped.push(Skipped {
                name: skill.name,
                reason: "a project skill has the same name".into(),
            });
            continue;
        }
        out.skills.push(skill);
    }
    out.skills.sort_by(|a, b| a.name.cmp(&b.name));
    out.skipped.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait SkillStore: Send + Sync {
    async fn create_skill(&self, skill: &Skill) -> Result<Saved>;

    async fn get_skill(&self, id: &str) -> Result<Option<Skill>>;

    async fn list_skills(&self, project_id: &str, user_id: &str) -> Result<Vec<Skill>>;

    async fn rewrite_skill(&self, id: &str, user_id: &str, rewrite: &Rewrite) -> Result<Saved>;

    async fn share_skill(&self, id: &str, user_id: &str) -> Result<Shift>;

    async fn unshare_skill(&self, id: &str, user_id: &str) -> Result<Shift>;

    async fn delete_skill(&self, id: &str, user_id: &str) -> Result<Removal>;

    async fn skill_uses(&self, id: &str) -> Result<Vec<Use>>;

    async fn set_line_skills(
        &self,
        factory_id: &str,
        automation_id: &str,
        skill_ids: &[String],
    ) -> Result<Attach>;

    async fn disabled_skills(&self, unit_id: &str) -> Result<Vec<String>>;

    async fn set_disabled_skills(&self, unit_id: &str, skill_ids: &[String]) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn at() -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn skill(id: &str, name: &str, scope: Scope, owner: &str) -> Skill {
        Skill {
            id: id.into(),
            project_id: "p1".into(),
            name: name.into(),
            description: "when".into(),
            instructions: "do".into(),
            scope,
            owner: owner.into(),
            created_by: "ana".into(),
            created_at: at(),
            updated_at: at(),
        }
    }

    #[rstest]
    #[case("review", true)]
    #[case("pr-review", true)]
    #[case("a", true)]
    #[case("v2-check", true)]
    #[case("  review  ", true)]
    #[case("", false)]
    #[case("   ", false)]
    #[case("Review", false)]
    #[case("pr_review", false)]
    #[case("pr review", false)]
    #[case("-review", false)]
    #[case("review-", false)]
    #[case("pr--review", false)]
    #[case("révision", false)]
    #[case("a/b", false)]
    #[case("../x", false)]
    fn a_name_is_lowercase_words_joined_by_single_dashes(#[case] raw: &str, #[case] valid: bool) {
        assert_eq!(Name::parse(raw).is_ok(), valid, "{raw:?}");
    }

    #[test]
    fn a_name_has_at_most_64_characters() {
        assert!(Name::parse(&"a".repeat(64)).is_ok());
        assert_eq!(Name::parse(&"a".repeat(65)), Err(RuleError::Name));
    }

    #[test]
    fn a_name_is_stored_without_surrounding_spaces() {
        assert_eq!(Name::parse("  review ").unwrap().as_str(), "review");
    }

    #[rstest]
    #[case("", Err(RuleError::DescriptionMissing))]
    #[case("   \n", Err(RuleError::DescriptionMissing))]
    #[case("Review a change", Ok("Review a change"))]
    #[case("  Review a change  ", Ok("Review a change"))]
    fn a_description_is_required(#[case] raw: &str, #[case] expected: Result<&str, RuleError>) {
        assert_eq!(description(raw), expected.map(str::to_owned));
    }

    #[test]
    fn a_description_has_at_most_1024_characters() {
        assert!(description(&"a".repeat(1024)).is_ok());
        assert_eq!(
            description(&"a".repeat(1025)),
            Err(RuleError::DescriptionTooLong)
        );
    }

    #[rstest]
    #[case("", Err(RuleError::InstructionsMissing))]
    #[case(" \t ", Err(RuleError::InstructionsMissing))]
    #[case("1. Read the spec", Ok("1. Read the spec"))]
    fn instructions_are_required(#[case] raw: &str, #[case] expected: Result<&str, RuleError>) {
        assert_eq!(instructions(raw), expected.map(str::to_owned));
    }

    #[test]
    fn instructions_have_at_most_20000_characters() {
        assert!(instructions(&"a".repeat(20_000)).is_ok());
        assert_eq!(
            instructions(&"a".repeat(20_001)),
            Err(RuleError::InstructionsTooLong)
        );
    }

    #[test]
    fn fields_report_the_first_broken_rule_in_order() {
        assert_eq!(Fields::parse("Bad", "", "").unwrap_err(), RuleError::Name);
        assert_eq!(
            Fields::parse("ok", "", "").unwrap_err(),
            RuleError::DescriptionMissing
        );
        assert_eq!(
            Fields::parse("ok", "d", "").unwrap_err(),
            RuleError::InstructionsMissing
        );
        assert!(Fields::parse("ok", "d", "i").is_ok());
    }

    #[test]
    fn a_rewrite_checks_only_the_fields_it_carries() {
        assert_eq!(Rewrite::parse(None, None, None), Ok(Rewrite::default()));
        assert_eq!(
            Rewrite::parse(None, Some(" "), None),
            Err(RuleError::DescriptionMissing)
        );
        assert_eq!(
            Rewrite::parse(Some("Bad"), None, None),
            Err(RuleError::Name)
        );
        let rewrite = Rewrite::parse(Some("new-name"), None, Some(" body ")).unwrap();
        assert_eq!(rewrite.name.unwrap().as_str(), "new-name");
        assert_eq!(rewrite.instructions.as_deref(), Some("body"));
    }

    #[rstest]
    #[case(Scope::Personal, "personal")]
    #[case(Scope::Project, "project")]
    fn scope_round_trips(#[case] scope: Scope, #[case] raw: &str) {
        assert_eq!(scope.as_str(), raw);
        assert_eq!(Scope::parse(raw).unwrap(), scope);
        assert_eq!(serde_json::to_value(scope).unwrap(), json!(raw));
    }

    #[rstest]
    #[case("")]
    #[case("Personal")]
    #[case("shared")]
    fn an_unknown_scope_is_refused(#[case] raw: &str) {
        assert!(Scope::parse(raw).is_err());
    }

    #[rstest]
    #[case(Scope::Personal, "ana", "ana", true)]
    #[case(Scope::Personal, "ana", "bob", false)]
    #[case(Scope::Project, "", "bob", true)]
    fn a_personal_skill_is_visible_to_its_owner_only(
        #[case] scope: Scope,
        #[case] owner: &str,
        #[case] user: &str,
        #[case] visible: bool,
    ) {
        assert_eq!(skill("s", "x", scope, owner).visible_to(user), visible);
    }

    #[rstest]
    #[case(Scope::Personal, "ana")]
    #[case(Scope::Project, "")]
    fn a_draft_is_owned_by_its_creator_only_when_personal(
        #[case] scope: Scope,
        #[case] owner: &str,
    ) {
        let fields = Fields::parse("review", "when", "do").unwrap();
        let draft = Skill::draft("s1".into(), "p1".into(), fields, scope, "ana", at());
        assert_eq!(draft.owner, owner);
        assert_eq!(draft.created_by, "ana");
        assert_eq!(draft.scope, scope);
        assert_eq!(draft.created_at, draft.updated_at);
    }

    #[test]
    fn the_markdown_of_a_skill_is_a_skill_file() {
        let mut one = skill("s", "pr-review", Scope::Project, "");
        one.description = "Review a change".into();
        one.instructions = "1. Read the spec".into();
        assert_eq!(
            one.markdown(),
            "---\nname: pr-review\ndescription: \"Review a change\"\n---\n\n1. Read the spec\n"
        );
    }

    #[rstest]
    #[case("a: b")]
    #[case("---\nname: evil")]
    #[case("line one\nline two")]
    #[case("quote \" and \\ slash")]
    #[case("# not a comment")]
    fn a_description_cannot_add_a_key_to_the_header(#[case] description: &str) {
        let mut one = skill("s", "review", Scope::Project, "");
        one.description = description.into();
        let markdown = one.markdown();
        let header = markdown
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .map(|(header, _)| header)
            .unwrap();
        assert_eq!(header.lines().count(), 2, "{header:?}");
        let parsed: serde_json::Value = serde_norway::from_str(header).unwrap();
        assert_eq!(parsed["description"], description);
        assert_eq!(parsed["name"], "review");
    }

    #[test]
    fn a_project_skill_wins_over_a_personal_skill_of_the_same_name() {
        let got = loadable(
            vec![
                skill("1", "review", Scope::Personal, "ana"),
                skill("2", "review", Scope::Project, ""),
                skill("3", "alpha", Scope::Personal, "ana"),
            ],
            &[],
        );
        let names: Vec<_> = got
            .skills
            .iter()
            .map(|s| (s.id.as_str(), s.scope))
            .collect();
        assert_eq!(names, [("3", Scope::Personal), ("2", Scope::Project)]);
        assert_eq!(
            got.skipped,
            [Skipped {
                name: "review".into(),
                reason: "a project skill has the same name".into()
            }]
        );
    }

    #[test]
    fn a_disabled_skill_is_not_loaded_and_not_reported() {
        let got = loadable(
            vec![
                skill("1", "b", Scope::Project, ""),
                skill("2", "a", Scope::Project, ""),
            ],
            &["1".to_owned(), "unknown".to_owned()],
        );
        assert_eq!(got.skills.len(), 1);
        assert_eq!(got.skills[0].name, "a");
        assert!(got.skipped.is_empty());
    }

    #[test]
    fn a_disabled_personal_skill_hides_its_name_clash() {
        let got = loadable(
            vec![
                skill("1", "review", Scope::Personal, "ana"),
                skill("2", "review", Scope::Project, ""),
            ],
            &["1".to_owned()],
        );
        assert!(got.skipped.is_empty());
        assert_eq!(got.skills.len(), 1);
    }

    #[test]
    fn nothing_to_load_is_empty() {
        assert_eq!(loadable(vec![], &[]), Loadable::default());
    }
}
