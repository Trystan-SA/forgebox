#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, SubsecRound, Utc};
use fb_sdk::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStatus, AppStore, AuditEntry,
    AuditFilter, AuditStore, AutomationFilter, AutomationRecord, AutomationStore, Error, Message,
    ProviderRecord, ProviderStore, SessionFilter, SessionRecord, SessionStore, TaskFilter,
    TaskRecord, TaskStatus, TaskStore, UserRecord, UserStore,
    provider::{ToolCall, ToolResult},
};
use fb_storage::PgStore;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

fn is_not_found<T: std::fmt::Debug>(res: fb_sdk::Result<T>) -> bool {
    matches!(res, Err(Error::NotFound(_)))
}

async fn new_task(s: &PgStore) -> TaskRecord {
    let task = TaskRecord {
        id: id("t"),
        prompt: "busy".into(),
        user_id: id("u"),
        created_at: now(),
        ..TaskRecord::default()
    };
    s.create_task(&task).await.unwrap();
    task
}

#[tokio::test]
async fn migrate_is_idempotent() {
    let s = store().await;
    s.migrate().await.unwrap();
    s.migrate().await.unwrap();
}

#[tokio::test]
async fn concurrent_migrations_do_not_race() {
    let s = store().await;
    let runs = (0..6).map(|_| {
        let s = s.clone();
        tokio::spawn(async move { s.migrate().await })
    });
    for run in runs {
        run.await.unwrap().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_migration_gives_way_to_writes_in_flight() {
    let s = store().await;
    let migrating = Arc::new(AtomicBool::new(true));

    let mut writers = Vec::new();
    for _ in 0..4 {
        let task = new_task(&s).await;
        let (s, migrating) = (s.clone(), Arc::clone(&migrating));
        writers.push(tokio::spawn(async move {
            let mut written = 0;
            while migrating.load(Ordering::Relaxed) {
                s.update_task(&task).await?;
                written += 1;
            }
            Ok::<u32, Error>(written)
        }));
    }

    let mut migrations = Vec::new();
    for _ in 0..8 {
        migrations.push(s.migrate().await);
    }
    migrating.store(false, Ordering::Relaxed);

    for writer in writers {
        let written = writer.await.unwrap().expect("a write in flight failed");
        assert!(written > 0);
    }
    for migration in migrations {
        migration.expect("a migration failed");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_migration_blocked_by_a_held_lock_lets_writes_through_and_ends_once_it_is_free() {
    let s = store().await;
    let task = new_task(&s).await;
    let mut holder = s.pool().begin().await.unwrap();
    sqlx::query("LOCK TABLE tasks IN ROW EXCLUSIVE MODE")
        .execute(&mut *holder)
        .await
        .unwrap();

    let migration = {
        let s = s.clone();
        tokio::spawn(async move { s.migrate().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert!(
        !migration.is_finished(),
        "the migration neither passed the locked table nor gave up"
    );
    tokio::time::timeout(std::time::Duration::from_millis(1500), s.update_task(&task))
        .await
        .expect("a write stalled behind the waiting migration")
        .unwrap();
    assert!(!migration.is_finished());

    holder.commit().await.unwrap();
    migration.await.unwrap().unwrap();
}

#[tokio::test]
async fn task_lifecycle() {
    let s = store().await;
    let user = id("u");
    let task = TaskRecord {
        id: id("t"),
        status: TaskStatus::Pending,
        prompt: "do it".into(),
        provider: "anthropic-api".into(),
        model: "m".into(),
        user_id: user.clone(),
        session_id: "s".into(),
        created_at: now(),
        ..TaskRecord::default()
    };
    s.create_task(&task).await.unwrap();

    let got = s.get_task(&task.id).await.unwrap();
    assert_eq!(got.prompt, "do it");
    assert_eq!(got.status, TaskStatus::Pending);
    assert_eq!(got.created_at, task.created_at);
    assert_eq!(got.cost, 0.0);

    let mut done = task.clone();
    done.status = TaskStatus::Completed;
    done.result = "ok".into();
    done.cost = 0.25;
    done.tokens_in = 10;
    done.tokens_out = 20;
    done.completed_at = Some(now());
    s.update_task(&done).await.unwrap();
    let got = s.get_task(&task.id).await.unwrap();
    assert_eq!(got.status, TaskStatus::Completed);
    assert_eq!(got.result, "ok");
    assert_eq!((got.tokens_in, got.tokens_out), (10, 20));
    assert_eq!(got.cost, 0.25);

    let listed = s
        .list_tasks(&TaskFilter {
            user_id: Some(user.clone()),
            status: Some(TaskStatus::Completed),
            ..TaskFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    let none = s
        .list_tasks(&TaskFilter {
            user_id: Some(user),
            status: Some(TaskStatus::Failed),
            ..TaskFilter::default()
        })
        .await
        .unwrap();
    assert!(none.is_empty());
    assert!(is_not_found(s.get_task("missing").await));
}

#[tokio::test]
async fn list_tasks_newest_first_with_limit() {
    let s = store().await;
    let user = id("u");
    for i in 0..3 {
        s.create_task(&TaskRecord {
            id: id("t"),
            prompt: format!("p{i}"),
            user_id: user.clone(),
            created_at: now() + Duration::seconds(i),
            ..TaskRecord::default()
        })
        .await
        .unwrap();
    }
    let got = s
        .list_tasks(&TaskFilter {
            user_id: Some(user),
            limit: 2,
            ..TaskFilter::default()
        })
        .await
        .unwrap();
    let prompts: Vec<_> = got.iter().map(|t| t.prompt.as_str()).collect();
    assert_eq!(prompts, ["p2", "p1"]);
}

#[tokio::test]
async fn session_and_transcript() {
    let s = store().await;
    let user = id("u");
    let created = now();
    let sess = SessionRecord {
        id: id("s"),
        user_id: user.clone(),
        provider: "p".into(),
        model: "m".into(),
        created_at: created,
        updated_at: created,
    };
    s.create_session(&sess).await.unwrap();
    assert_eq!(s.get_session(&sess.id).await.unwrap(), sess);

    let mut touched = sess.clone();
    touched.updated_at = created + Duration::seconds(5);
    s.update_session(&touched).await.unwrap();
    assert_eq!(s.get_session(&sess.id).await.unwrap(), touched);
    let listed = s
        .list_sessions(&SessionFilter {
            user_id: Some(user),
            ..SessionFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(listed, [touched]);

    let first = Message {
        role: "user".into(),
        content: "hi".into(),
        ..Message::default()
    };
    let second = Message {
        role: "assistant".into(),
        content: String::new(),
        tool_calls: vec![ToolCall {
            id: "c1".into(),
            name: "bash".into(),
            input: serde_json::json!({"cmd": "ls"}),
        }],
        tool_results: vec![ToolResult {
            tool_call_id: "c1".into(),
            content: "out".into(),
            is_error: false,
        }],
    };
    s.append_message(&sess.id, &first).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    s.append_message(&sess.id, &second).await.unwrap();
    assert_eq!(s.get_transcript(&sess.id).await.unwrap(), [first, second]);
    assert!(s.get_transcript("none").await.unwrap().is_empty());
}

#[tokio::test]
async fn audit_entries() {
    let s = store().await;
    let (user, task) = (id("u"), id("t"));
    let entry = AuditEntry {
        id: id("a"),
        timestamp: now(),
        user_id: user.clone(),
        task_id: task.clone(),
        action: "tool.exec".into(),
        tool: "bash".into(),
        decision: "deny".into(),
        reason: "policy".into(),
    };
    s.log_audit_entry(&entry).await.unwrap();
    let got = s
        .list_audit_entries(&AuditFilter {
            user_id: Some(user),
            task_id: Some(task),
            ..AuditFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(got, [entry]);
}

#[tokio::test]
async fn users() {
    let s = store().await;
    let before = s.count_users().await.unwrap();
    let user = UserRecord {
        id: id("u"),
        name: "Ada".into(),
        email: format!("{}@example.com", Uuid::new_v4()),
        password_hash: "hash".into(),
        role: "admin".into(),
        disabled: true,
        ..UserRecord::default()
    };
    s.create_user(&user).await.unwrap();
    assert_eq!(s.get_user(&user.id).await.unwrap(), user);
    assert_eq!(s.get_user_by_email(&user.email).await.unwrap(), user);
    assert_eq!(s.count_users().await.unwrap(), before + 1);
    assert!(
        s.list_users()
            .await
            .unwrap()
            .iter()
            .any(|u| u.id == user.id)
    );
    assert!(is_not_found(s.get_user("missing").await));
    assert!(s.create_user(&user).await.is_err(), "duplicate id");
}

fn automation(created_by: &str, sharing: &str) -> AutomationRecord {
    AutomationRecord {
        id: id("au"),
        name: "n".into(),
        description: "d".into(),
        created_by: created_by.into(),
        sharing: sharing.into(),
        trigger: "{}".into(),
        nodes: "[]".into(),
        edges: "[]".into(),
        enabled: true,
        created_at: now(),
        updated_at: now(),
        ..AutomationRecord::default()
    }
}

#[tokio::test]
async fn automations_crud_and_visibility() {
    let s = store().await;
    let (owner, other) = (id("u"), id("u"));
    let mine = automation(&owner, "personal");
    let org = automation(&owner, "org");
    s.create_automation(&mine).await.unwrap();
    s.create_automation(&org).await.unwrap();
    assert_eq!(s.get_automation(&mine.id).await.unwrap(), mine);

    let mut changed = mine.clone();
    changed.name = "renamed".into();
    changed.enabled = false;
    s.update_automation(&changed).await.unwrap();
    assert_eq!(s.get_automation(&mine.id).await.unwrap(), changed);

    let ids = |list: Vec<AutomationRecord>| list.into_iter().map(|a| a.id).collect::<Vec<_>>();
    let seen_by_other = ids(s
        .list_automations(&AutomationFilter {
            user_id: Some(other),
            ..AutomationFilter::default()
        })
        .await
        .unwrap());
    assert!(seen_by_other.contains(&org.id));
    assert!(!seen_by_other.contains(&mine.id));
    let seen_by_owner = ids(s
        .list_automations(&AutomationFilter {
            user_id: Some(owner),
            ..AutomationFilter::default()
        })
        .await
        .unwrap());
    assert!(seen_by_owner.contains(&mine.id) && seen_by_owner.contains(&org.id));

    s.delete_automation(&mine.id).await.unwrap();
    assert!(is_not_found(s.get_automation(&mine.id).await));
}

#[tokio::test]
async fn apps_crud_and_status_filter() {
    let s = store().await;
    let owner = id("u");
    let app = AppRecord {
        id: id("app"),
        name: "n".into(),
        created_by: owner.clone(),
        sharing: "personal".into(),
        status: AppStatus::Draft,
        tools: "[]".into(),
        config: "{}".into(),
        url: String::new(),
        enabled: true,
        created_at: now(),
        updated_at: now(),
        ..AppRecord::default()
    };
    s.create_app(&app).await.unwrap();
    assert_eq!(s.get_app(&app.id).await.unwrap(), app);

    let mut running = app.clone();
    running.status = AppStatus::Running;
    running.url = "http://x".into();
    s.update_app(&running).await.unwrap();
    assert_eq!(s.get_app(&app.id).await.unwrap(), running);

    let filter = |status| AppFilter {
        user_id: Some(owner.clone()),
        status: Some(status),
        ..AppFilter::default()
    };
    assert_eq!(
        s.list_apps(&filter(AppStatus::Running))
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.list_apps(&filter(AppStatus::Draft))
            .await
            .unwrap()
            .is_empty()
    );
    s.delete_app(&app.id).await.unwrap();
    assert!(is_not_found(s.get_app(&app.id).await));
}

#[tokio::test]
async fn provider_keeps_sealed_config_readable_by_fb_crypto() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let plaintext = br#"{"api_key":"sk-test"}"#;
    let kind = id("type");
    let created = s
        .insert_provider(&ProviderRecord {
            provider_type: kind.clone(),
            name: kind.clone(),
            config_encrypted: secret_box.encrypt(plaintext).unwrap(),
            ..ProviderRecord::default()
        })
        .await
        .unwrap();
    assert!(!created.id.is_empty());

    let got = s.get_provider(&created.id).await.unwrap();
    assert_eq!(got.config_encrypted, created.config_encrypted);
    assert_eq!(
        secret_box.decrypt(&got.config_encrypted).unwrap(),
        plaintext
    );
    assert!(
        s.list_providers()
            .await
            .unwrap()
            .iter()
            .any(|p| p.id == got.id)
    );

    let dup = s
        .create_provider(&ProviderRecord {
            provider_type: kind,
            name: "other".into(),
            config_encrypted: "x".into(),
            ..ProviderRecord::default()
        })
        .await;
    assert!(dup.is_err(), "one row per type");

    let mut renamed = got.clone();
    renamed.name = "renamed".into();
    let stored = s.modify_provider(&renamed).await.unwrap();
    assert!(stored.updated_at >= got.updated_at);
    assert_eq!(s.get_provider(&got.id).await.unwrap().name, "renamed");
    s.delete_provider(&got.id).await.unwrap();
    assert!(is_not_found(s.get_provider(&got.id).await));
}

#[tokio::test]
async fn agents_visibility_and_generated_fields() {
    let s = store().await;
    let (owner, other) = (id("u"), id("u"));
    let personal = s
        .insert_agent(&AgentRecord {
            name: "a".into(),
            tools: "[]".into(),
            sharing: "personal".into(),
            created_by: owner.clone(),
            ..AgentRecord::default()
        })
        .await
        .unwrap();
    assert!(!personal.id.is_empty());
    assert_ne!(personal.created_at, DateTime::<Utc>::default());
    let org = s
        .insert_agent(&AgentRecord {
            name: "b".into(),
            tools: "[]".into(),
            sharing: "org".into(),
            created_by: owner.clone(),
            ..AgentRecord::default()
        })
        .await
        .unwrap();

    let list = |user: Option<String>| {
        let s = s.clone();
        async move {
            s.list_agents(&AgentFilter {
                user_id: user,
                ..AgentFilter::default()
            })
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect::<Vec<_>>()
        }
    };
    let for_other = list(Some(other)).await;
    assert!(for_other.contains(&org.id) && !for_other.contains(&personal.id));
    let for_owner = list(Some(owner)).await;
    assert!(for_owner.contains(&org.id) && for_owner.contains(&personal.id));
    let unfiltered = list(None).await;
    assert!(unfiltered.contains(&org.id) && unfiltered.contains(&personal.id));

    let mut edited = personal.clone();
    edited.system_prompt = "be brief".into();
    let stored = s.modify_agent(&edited).await.unwrap();
    assert_eq!(
        s.get_agent(&personal.id).await.unwrap().system_prompt,
        "be brief"
    );
    assert!(stored.updated_at >= personal.updated_at);
    s.delete_agent(&personal.id).await.unwrap();
    assert!(is_not_found(s.get_agent(&personal.id).await));
}

#[tokio::test]
async fn interrupted_status_round_trips() {
    let s = store().await;
    let task = TaskRecord {
        id: id("task"),
        status: TaskStatus::Pending,
        prompt: "p".into(),
        created_at: now(),
        ..TaskRecord::default()
    };
    s.create_task(&task).await.unwrap();
    let mut stopped = task.clone();
    stopped.status = TaskStatus::Interrupted;
    s.update_task(&stopped).await.unwrap();
    assert_eq!(
        s.get_task(&task.id).await.unwrap().status,
        TaskStatus::Interrupted
    );
}
