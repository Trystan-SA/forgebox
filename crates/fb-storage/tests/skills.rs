#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, SubsecRound, Utc};
use fb_sdk::{AutomationRecord, AutomationStore};
use fb_storage::{
    Addition, Attach, Factory, FactoryStore, Fields, Line, PgStore, Place, Project, ProjectStore,
    Removal, Rewrite, Saved, Scope, Shift, Skill, SkillStore, Unit, UnitStore,
};
use uuid::Uuid;

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

async fn project(s: &PgStore) -> Project {
    let project_id = id("project");
    let project = Project {
        name: "shop".into(),
        repository: format!("https://git.example.com/acme/{project_id}.git"),
        id: project_id,
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    assert_eq!(s.create_project(&project).await.unwrap(), Addition::Added);
    project
}

fn draft(project_id: &str, name: &str, scope: Scope, user: &str) -> Skill {
    Skill::draft(
        id("skill"),
        project_id.to_owned(),
        Fields::parse(name, "when to use it", "do this").unwrap(),
        scope,
        user,
        now(),
    )
}

async fn created(s: &PgStore, project_id: &str, name: &str, scope: Scope, user: &str) -> Skill {
    let skill = draft(project_id, name, scope, user);
    assert_eq!(
        s.create_skill(&skill).await.unwrap(),
        Saved::Saved(skill.clone())
    );
    skill
}

async fn factory_with_line(s: &PgStore, project_id: &str) -> (Factory, String) {
    let automation_id = id("auto");
    s.create_automation(&AutomationRecord {
        id: automation_id.clone(),
        name: "Review".into(),
        created_by: "ana".into(),
        sharing: "personal".into(),
        trigger: "{}".into(),
        nodes: "[]".into(),
        edges: "[]".into(),
        enabled: true,
        created_at: now(),
        updated_at: now(),
        ..AutomationRecord::default()
    })
    .await
    .unwrap();
    let factory = Factory {
        id: id("factory"),
        project_id: project_id.to_owned(),
        name: "Product factory".into(),
        entries: vec![],
        exits: Vec::new(),
        lines: vec![Line {
            at: None,
            kind: fb_storage::LineKind::Workflow,
            body: String::new(),
            harness: None,
            model: String::new(),
            router: None,
            automation_id: automation_id.clone(),
            name: "Review".into(),
            skills: vec![],
            next: Vec::new(),
        }],
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    s.create_factory(&factory).await.unwrap();
    (factory, automation_id)
}

async fn unit_of(s: &PgStore, project_id: &str, holder: &str) -> Unit {
    let unit = Unit {
        id: id("unit"),
        project_id: project_id.to_owned(),
        title: "Fix".into(),
        request: String::new(),
        branch: String::new(),
        place: Place::Workbench,
        holder: holder.to_owned(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: holder.to_owned(),
        created_at: now(),
        updated_at: now(),
    };
    s.create_unit(&unit).await.unwrap();
    unit
}

fn shifted(outcome: Shift) -> Skill {
    match outcome {
        Shift::Shifted(skill) => skill,
        other => panic!("not shifted: {other:?}"),
    }
}

#[tokio::test]
async fn a_skill_is_read_back_as_it_was_created() {
    let s = store().await;
    let p = project(&s).await;
    let skill = created(&s, &p.id, "pr-review", Scope::Personal, "ana").await;
    assert_eq!(s.get_skill(&skill.id).await.unwrap(), Some(skill.clone()));
    assert_eq!(skill.owner, "ana");
    assert_eq!(s.get_skill("missing").await.unwrap(), None);
}

#[tokio::test]
async fn a_list_holds_the_project_skills_and_the_callers_personal_ones() {
    let s = store().await;
    let p = project(&s).await;
    let other = project(&s).await;
    created(&s, &p.id, "b-shared", Scope::Project, "ana").await;
    created(&s, &p.id, "a-mine", Scope::Personal, "ana").await;
    created(&s, &p.id, "c-theirs", Scope::Personal, "bob").await;
    created(&s, &other.id, "elsewhere", Scope::Project, "ana").await;
    let names =
        |skills: Vec<Skill>| -> Vec<String> { skills.into_iter().map(|s| s.name).collect() };
    assert_eq!(
        names(s.list_skills(&p.id, "ana").await.unwrap()),
        ["a-mine", "b-shared"]
    );
    assert_eq!(
        names(s.list_skills(&p.id, "bob").await.unwrap()),
        ["b-shared", "c-theirs"]
    );
}

#[tokio::test]
async fn a_name_is_unique_among_project_skills_and_among_a_persons_own() {
    let s = store().await;
    let p = project(&s).await;
    created(&s, &p.id, "review", Scope::Project, "ana").await;
    assert_eq!(
        s.create_skill(&draft(&p.id, "review", Scope::Project, "bob"))
            .await
            .unwrap(),
        Saved::NameTaken
    );
    assert_eq!(
        s.create_skill(&draft(&p.id, "review", Scope::Personal, "bob"))
            .await
            .unwrap(),
        Saved::NameTaken,
        "a personal skill cannot take the name of a project skill"
    );
    created(&s, &p.id, "notes", Scope::Personal, "ana").await;
    created(&s, &p.id, "notes", Scope::Personal, "bob").await;
    assert_eq!(
        s.create_skill(&draft(&p.id, "notes", Scope::Personal, "ana"))
            .await
            .unwrap(),
        Saved::NameTaken
    );
    created(&s, &p.id, "notes", Scope::Project, "cleo").await;
}

#[tokio::test]
async fn a_rewrite_changes_only_the_given_fields() {
    let s = store().await;
    let p = project(&s).await;
    let skill = created(&s, &p.id, "review", Scope::Personal, "ana").await;
    let rewrite = Rewrite::parse(None, Some("new description"), None).unwrap();
    let Saved::Saved(saved) = s.rewrite_skill(&skill.id, "ana", &rewrite).await.unwrap() else {
        panic!("not saved");
    };
    assert_eq!(saved.description, "new description");
    assert_eq!(saved.name, "review");
    assert_eq!(saved.instructions, "do this");
    assert!(saved.updated_at >= skill.updated_at);
    let renamed = Rewrite::parse(Some("renamed"), None, None).unwrap();
    let Saved::Saved(saved) = s.rewrite_skill(&skill.id, "ana", &renamed).await.unwrap() else {
        panic!("not renamed");
    };
    assert_eq!(saved.name, "renamed");
}

#[tokio::test]
async fn a_rewrite_never_takes_a_used_name_nor_reaches_a_foreign_skill() {
    let s = store().await;
    let p = project(&s).await;
    created(&s, &p.id, "taken", Scope::Project, "ana").await;
    let mine = created(&s, &p.id, "mine", Scope::Personal, "ana").await;
    let other = created(&s, &p.id, "other", Scope::Personal, "ana").await;
    let to_taken = Rewrite::parse(Some("taken"), None, None).unwrap();
    assert_eq!(
        s.rewrite_skill(&mine.id, "ana", &to_taken).await.unwrap(),
        Saved::NameTaken
    );
    let to_other = Rewrite::parse(Some("other"), None, None).unwrap();
    assert_eq!(
        s.rewrite_skill(&mine.id, "ana", &to_other).await.unwrap(),
        Saved::NameTaken
    );
    let body = Rewrite::parse(None, None, Some("hijacked")).unwrap();
    assert_eq!(
        s.rewrite_skill(&other.id, "bob", &body).await.unwrap(),
        Saved::Missing
    );
    assert_eq!(
        s.rewrite_skill("missing", "ana", &body).await.unwrap(),
        Saved::Missing
    );
}

#[tokio::test]
async fn sharing_makes_a_personal_skill_a_project_skill() {
    let s = store().await;
    let p = project(&s).await;
    let skill = created(&s, &p.id, "review", Scope::Personal, "ana").await;
    assert_eq!(
        s.share_skill(&skill.id, "bob").await.unwrap(),
        Shift::Missing
    );
    let shared = shifted(s.share_skill(&skill.id, "ana").await.unwrap());
    assert_eq!(shared.scope, Scope::Project);
    assert_eq!(shared.owner, "");
    assert_eq!(shared.created_by, "ana");
    assert_eq!(
        s.share_skill(&skill.id, "ana").await.unwrap(),
        Shift::Refused(shared.clone())
    );
    assert!(
        s.list_skills(&p.id, "bob")
            .await
            .unwrap()
            .iter()
            .any(|skill| skill.id == shared.id)
    );
}

#[tokio::test]
async fn sharing_is_refused_when_a_project_skill_has_the_name() {
    let s = store().await;
    let p = project(&s).await;
    let first = created(&s, &p.id, "review", Scope::Personal, "ana").await;
    created(&s, &p.id, "review", Scope::Personal, "bob").await;
    shifted(s.share_skill(&first.id, "ana").await.unwrap());
    let second = s
        .list_skills(&p.id, "bob")
        .await
        .unwrap()
        .into_iter()
        .find(|skill| skill.scope == Scope::Personal)
        .unwrap();
    assert_eq!(
        s.share_skill(&second.id, "bob").await.unwrap(),
        Shift::NameTaken
    );
}

#[tokio::test]
async fn unsharing_gives_the_skill_to_the_caller_and_takes_it_off_every_line() {
    let s = store().await;
    let p = project(&s).await;
    let (factory, line) = factory_with_line(&s, &p.id).await;
    let skill = created(&s, &p.id, "review", Scope::Project, "ana").await;
    assert_eq!(
        s.set_line_skills(&factory.id, &line, std::slice::from_ref(&skill.id))
            .await
            .unwrap(),
        Attach::Set
    );
    assert_eq!(s.skill_uses(&skill.id).await.unwrap().len(), 1);
    let unshared = shifted(s.unshare_skill(&skill.id, "bob").await.unwrap());
    assert_eq!(unshared.scope, Scope::Personal);
    assert_eq!(unshared.owner, "bob");
    assert!(s.skill_uses(&skill.id).await.unwrap().is_empty());
    let read = s.get_factory(&factory.id).await.unwrap().unwrap();
    assert!(read.lines[0].skills.is_empty());
    assert_eq!(
        s.unshare_skill(&skill.id, "bob").await.unwrap(),
        Shift::Refused(unshared.clone())
    );
    assert_eq!(
        s.unshare_skill(&skill.id, "ana").await.unwrap(),
        Shift::Missing
    );
}

#[tokio::test]
async fn unsharing_is_refused_when_the_person_already_has_the_name() {
    let s = store().await;
    let p = project(&s).await;
    let skill = created(&s, &p.id, "review", Scope::Project, "ana").await;
    sqlx::query(
        "INSERT INTO skills (id, project_id, name, description, instructions, scope, owner,
                             created_by, created_at, updated_at)
         VALUES ($1, $2, 'review', 'd', 'i', 'personal', 'bob', 'bob', NOW(), NOW())",
    )
    .bind(id("skill"))
    .bind(&p.id)
    .execute(s.pool())
    .await
    .unwrap();
    assert_eq!(
        s.unshare_skill(&skill.id, "bob").await.unwrap(),
        Shift::NameTaken
    );
    assert_eq!(
        s.get_skill(&skill.id).await.unwrap().unwrap().scope,
        Scope::Project
    );
}

#[tokio::test]
async fn a_delete_reaches_the_project_skills_and_the_callers_own() {
    let s = store().await;
    let p = project(&s).await;
    let mine = created(&s, &p.id, "mine", Scope::Personal, "ana").await;
    let shared = created(&s, &p.id, "shared", Scope::Project, "ana").await;
    assert_eq!(
        s.delete_skill(&mine.id, "bob").await.unwrap(),
        Removal::Missing
    );
    assert_eq!(
        s.delete_skill(&mine.id, "ana").await.unwrap(),
        Removal::Removed
    );
    assert_eq!(
        s.delete_skill(&shared.id, "bob").await.unwrap(),
        Removal::Removed
    );
    assert_eq!(
        s.delete_skill(&shared.id, "bob").await.unwrap(),
        Removal::Missing
    );
}

#[tokio::test]
async fn a_line_carries_project_skills_in_order_and_replaces_them_as_a_whole() {
    let s = store().await;
    let p = project(&s).await;
    let (factory, line) = factory_with_line(&s, &p.id).await;
    let a = created(&s, &p.id, "alpha", Scope::Project, "ana").await;
    let b = created(&s, &p.id, "beta", Scope::Project, "ana").await;
    let ids = vec![b.id.clone(), a.id.clone()];
    assert_eq!(
        s.set_line_skills(&factory.id, &line, &ids).await.unwrap(),
        Attach::Set
    );
    let read = s.get_factory(&factory.id).await.unwrap().unwrap();
    let names: Vec<_> = read.lines[0]
        .skills
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(names, ["beta", "alpha"]);
    assert_eq!(read.lines[0].skills[0].description, "when to use it");
    let listed = s.list_factories(Some(&p.id)).await.unwrap();
    assert_eq!(listed[0].lines[0].skills.len(), 2);
    assert_eq!(
        s.set_line_skills(&factory.id, &line, std::slice::from_ref(&a.id))
            .await
            .unwrap(),
        Attach::Set
    );
    let read = s.get_factory(&factory.id).await.unwrap().unwrap();
    assert_eq!(read.lines[0].skills.len(), 1);
    assert_eq!(
        s.set_line_skills(&factory.id, &line, &[]).await.unwrap(),
        Attach::Set
    );
    assert!(
        s.get_factory(&factory.id).await.unwrap().unwrap().lines[0]
            .skills
            .is_empty()
    );
}

#[tokio::test]
async fn a_line_refuses_a_personal_or_unknown_skill_and_keeps_what_it_had() {
    let s = store().await;
    let p = project(&s).await;
    let (factory, line) = factory_with_line(&s, &p.id).await;
    let kept = created(&s, &p.id, "kept", Scope::Project, "ana").await;
    let personal = created(&s, &p.id, "private", Scope::Personal, "ana").await;
    s.set_line_skills(&factory.id, &line, std::slice::from_ref(&kept.id))
        .await
        .unwrap();
    for refused in [personal.id.clone(), "missing".to_owned()] {
        let ids = vec![kept.id.clone(), refused.clone()];
        assert_eq!(
            s.set_line_skills(&factory.id, &line, &ids).await.unwrap(),
            Attach::Refused(refused)
        );
    }
    let read = s.get_factory(&factory.id).await.unwrap().unwrap();
    assert_eq!(read.lines[0].skills.len(), 1);
    assert_eq!(read.lines[0].skills[0].id, kept.id);
    assert_eq!(
        s.set_line_skills(&factory.id, "no-line", &[])
            .await
            .unwrap(),
        Attach::Missing
    );
    assert_eq!(
        s.set_line_skills("no-factory", &line, &[]).await.unwrap(),
        Attach::Missing
    );
}

#[tokio::test]
async fn a_revision_keeps_the_skills_of_a_line_that_stays() {
    let s = store().await;
    let p = project(&s).await;
    let (factory, line) = factory_with_line(&s, &p.id).await;
    let skill = created(&s, &p.id, "review", Scope::Project, "ana").await;
    s.set_line_skills(&factory.id, &line, std::slice::from_ref(&skill.id))
        .await
        .unwrap();

    s.revise_factory(
        &factory.id,
        "Renamed",
        &[],
        &[],
        &[Line::workflow(&line, "")],
        now(),
    )
    .await
    .unwrap();

    let read = s.get_factory(&factory.id).await.unwrap().unwrap();
    assert_eq!(read.lines[0].skills.len(), 1);
    assert_eq!(read.lines[0].skills[0].id, skill.id);
}

#[tokio::test]
async fn deleting_a_skill_or_a_factory_takes_it_off_the_lines() {
    let s = store().await;
    let p = project(&s).await;
    let (factory, line) = factory_with_line(&s, &p.id).await;
    let skill = created(&s, &p.id, "review", Scope::Project, "ana").await;
    s.set_line_skills(&factory.id, &line, std::slice::from_ref(&skill.id))
        .await
        .unwrap();
    let uses = s.skill_uses(&skill.id).await.unwrap();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].factory_id, factory.id);
    assert_eq!(uses[0].factory_name, "Product factory");
    assert_eq!(uses[0].automation_id, line);
    assert_eq!(uses[0].line_name, "Review");
    assert_eq!(
        s.delete_factory(&factory.id).await.unwrap(),
        Removal::Removed
    );
    assert!(s.skill_uses(&skill.id).await.unwrap().is_empty());
    assert!(s.get_skill(&skill.id).await.unwrap().is_some());
    let (again, line) = factory_with_line(&s, &p.id).await;
    s.set_line_skills(&again.id, &line, std::slice::from_ref(&skill.id))
        .await
        .unwrap();
    s.delete_skill(&skill.id, "ana").await.unwrap();
    assert!(
        s.get_factory(&again.id).await.unwrap().unwrap().lines[0]
            .skills
            .is_empty()
    );
}

#[tokio::test]
async fn the_disabled_skills_of_a_unit_are_replaced_as_a_whole() {
    let s = store().await;
    let p = project(&s).await;
    let unit = unit_of(&s, &p.id, "ana").await;
    let a = created(&s, &p.id, "alpha", Scope::Project, "ana").await;
    let b = created(&s, &p.id, "beta", Scope::Project, "ana").await;
    assert!(s.disabled_skills(&unit.id).await.unwrap().is_empty());
    s.set_disabled_skills(&unit.id, &[a.id.clone(), b.id.clone(), a.id.clone()])
        .await
        .unwrap();
    let mut expected = vec![a.id.clone(), b.id.clone()];
    expected.sort();
    assert_eq!(s.disabled_skills(&unit.id).await.unwrap(), expected);
    s.set_disabled_skills(&unit.id, std::slice::from_ref(&b.id))
        .await
        .unwrap();
    assert_eq!(
        s.disabled_skills(&unit.id).await.unwrap(),
        std::slice::from_ref(&b.id)
    );
    s.delete_skill(&b.id, "ana").await.unwrap();
    assert!(s.disabled_skills(&unit.id).await.unwrap().is_empty());
    assert!(
        s.set_disabled_skills(&unit.id, &["missing".to_owned()])
            .await
            .is_err(),
        "an unknown skill cannot be disabled"
    );
}

#[tokio::test]
async fn deleting_a_project_deletes_its_skills() {
    let s = store().await;
    let p = project(&s).await;
    let skill = created(&s, &p.id, "review", Scope::Project, "ana").await;
    assert_eq!(s.delete_project(&p.id).await.unwrap(), Removal::Removed);
    assert_eq!(s.get_skill(&skill.id).await.unwrap(), None);
}
