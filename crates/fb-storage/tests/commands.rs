#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, SubsecRound, Utc};
use fb_storage::{
    Addition, CommandStore, Kept, PgStore, Project, ProjectCommand, ProjectStore, Removal,
};
use fb_workbench::Command;
use uuid::Uuid;

fn dsn() -> String {
    std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector")
}

async fn store() -> PgStore {
    PgStore::connect(&dsn()).await.expect("connect and migrate")
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

async fn project(s: &PgStore) -> String {
    let project_id = id("project");
    let project = Project {
        name: "shop".into(),
        repository: format!("https://git.example.com/acme/{project_id}.git"),
        id: project_id.clone(),
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    assert_eq!(s.create_project(&project).await.unwrap(), Addition::Added);
    project_id
}

fn draft(project_id: &str, name: &str, kind: &str, text: &str) -> ProjectCommand {
    let at = now();
    ProjectCommand {
        id: id("command"),
        project_id: project_id.to_owned(),
        command: Command::parse(name, kind, text).unwrap(),
        created_by: "ana".into(),
        created_at: at,
        updated_at: at,
    }
}

async fn added(s: &PgStore, new: &ProjectCommand) {
    assert_eq!(s.add_command(new).await.unwrap(), Kept::Kept(new.clone()));
}

#[tokio::test]
async fn commands_are_read_back_as_written_oldest_first() {
    let s = store().await;
    let project_id = project(&s).await;
    let shell = draft(&project_id, "", "shell", "echo 'it''s'\nnpm run dev");
    let mut claude = draft(&project_id, "API", "claude", "Start the \"API\" — é");
    claude.created_at += chrono::Duration::seconds(1);
    added(&s, &shell).await;
    added(&s, &claude).await;
    added(&s, &draft(&project(&s).await, "", "shell", "elsewhere")).await;

    assert_eq!(
        s.list_commands(&project_id).await.unwrap(),
        vec![shell.clone(), claude.clone()]
    );
    assert_eq!(
        s.get_command(&project_id, &claude.id).await.unwrap(),
        Some(claude)
    );
}

#[tokio::test]
async fn a_command_is_reached_through_its_own_project_only() {
    let s = store().await;
    let mine = project(&s).await;
    let other = project(&s).await;
    let command = draft(&mine, "", "shell", "make dev");
    added(&s, &command).await;

    let revised = Command::parse("", "shell", "make all").unwrap();
    assert_eq!(s.get_command(&other, &command.id).await.unwrap(), None);
    assert_eq!(
        s.revise_command(&other, &command.id, &revised)
            .await
            .unwrap(),
        Kept::Missing
    );
    assert_eq!(
        s.remove_command(&other, &command.id).await.unwrap(),
        Removal::Missing
    );
    assert_eq!(s.list_commands(&mine).await.unwrap(), vec![command]);
}

#[tokio::test]
async fn a_name_is_taken_once_in_a_project() {
    let s = store().await;
    let project_id = project(&s).await;
    added(&s, &draft(&project_id, "Start", "shell", "make dev")).await;
    let other = draft(&project_id, "start", "shell", "make dev");
    added(&s, &other).await;

    let again = draft(&project_id, "Start", "claude", "Start it");
    assert_eq!(s.add_command(&again).await.unwrap(), Kept::NameTaken);
    assert_eq!(
        s.revise_command(&project_id, &other.id, &again.command)
            .await
            .unwrap(),
        Kept::NameTaken
    );
    added(&s, &draft(&project(&s).await, "Start", "shell", "make dev")).await;
    assert_eq!(s.list_commands(&project_id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn of_several_people_taking_a_name_together_one_wins() {
    let s = store().await;
    let project_id = project(&s).await;
    let mut racing = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let s = s.clone();
        let new = draft(&project_id, "Start", "shell", "make dev");
        racing.spawn(async move { s.add_command(&new).await.unwrap() });
    }
    let outcomes = racing.join_all().await;
    let kept = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Kept::Kept(_)))
        .count();
    assert_eq!(kept, 1);
    assert_eq!(s.list_commands(&project_id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn revising_replaces_the_three_fields_and_keeps_who_added_it() {
    let s = store().await;
    let project_id = project(&s).await;
    let command = draft(&project_id, "Start", "shell", "make dev");
    added(&s, &command).await;
    let revised = Command::parse("Start", "copilot", "Start it").unwrap();

    let Kept::Kept(saved) = s
        .revise_command(&project_id, &command.id, &revised)
        .await
        .unwrap()
    else {
        panic!("not revised");
    };
    assert_eq!(saved.command, revised);
    assert_eq!(saved.created_by, "ana");
    assert_eq!(saved.created_at, command.created_at);
    assert!(saved.updated_at > command.updated_at);
    assert_eq!(s.list_commands(&project_id).await.unwrap(), vec![saved]);
}

#[tokio::test]
async fn a_removed_command_is_gone_and_is_removed_once() {
    let s = store().await;
    let project_id = project(&s).await;
    let command = draft(&project_id, "", "shell", "make dev");
    added(&s, &command).await;
    for expected in [Removal::Removed, Removal::Missing] {
        assert_eq!(
            s.remove_command(&project_id, &command.id).await.unwrap(),
            expected
        );
    }
    assert!(s.list_commands(&project_id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_command_needs_a_project_that_exists() {
    let s = store().await;
    let outcome = s
        .add_command(&draft(&id("project"), "", "shell", "make dev"))
        .await
        .unwrap();
    assert_eq!(outcome, Kept::Missing);
}

#[tokio::test]
async fn deleting_a_project_deletes_its_commands() {
    let s = store().await;
    let project_id = project(&s).await;
    added(&s, &draft(&project_id, "", "shell", "make dev")).await;
    assert_eq!(
        s.delete_project(&project_id).await.unwrap(),
        Removal::Removed
    );
    assert!(s.list_commands(&project_id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_stored_command_that_breaks_a_rule_is_an_error_not_a_default() {
    let s = store().await;
    let project_id = project(&s).await;
    let pool = sqlx::PgPool::connect(&dsn()).await.unwrap();
    sqlx::query(
        "INSERT INTO project_commands
            (id, project_id, name, kind, text, created_by, created_at, updated_at)
         VALUES ($1, $2, 'a', 'codex', 'x', 'ana', now(), now())",
    )
    .bind(id("command"))
    .bind(&project_id)
    .execute(&pool)
    .await
    .unwrap();
    let err = s.list_commands(&project_id).await.unwrap_err();
    assert!(err.to_string().contains("kind must be one of"), "{err}");
}
