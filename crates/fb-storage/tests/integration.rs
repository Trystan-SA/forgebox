//! Tests against a live PostgreSQL with the pgvector extension.
//!
//! Run with `FORGEBOX_TEST_DATABASE_URL=postgres://... cargo test -p
//! fb-storage --features integration`. Every test uses fresh random ids, so
//! tests share one database without cleaning it.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, SubsecRound, Utc};
use fb_sdk::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStatus, AppStore, AuditEntry,
    AuditFilter, AuditStore, AutomationFilter, AutomationRecord, AutomationStore, BrainFile,
    BrainGraph, BrainLink, BrainRecord, BrainStore, DreamProposal, DreamProposalStatus, Error,
    GraphCluster, GraphNode, Message, ProviderRecord, ProviderStore, SessionFilter, SessionRecord,
    SessionStore, TaskFilter, TaskRecord, TaskStatus, TaskStore, UserRecord, UserStore,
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

/// Postgres keeps microseconds; chrono keeps nanoseconds.
fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

fn is_not_found<T: std::fmt::Debug>(res: fb_sdk::Result<T>) -> bool {
    matches!(res, Err(Error::NotFound(_)))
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
    let brain = new_brain(&s).await;
    let migrating = Arc::new(AtomicBool::new(true));

    let mut writers = Vec::new();
    for n in 0..4 {
        let f = file(&brain, &format!("busy-{n}"), Vec::new());
        s.create_file(&f).await.unwrap();
        let (s, migrating) = (s.clone(), Arc::clone(&migrating));
        writers.push(tokio::spawn(async move {
            let tags = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
            let mut written = 0;
            while migrating.load(Ordering::Relaxed) {
                s.set_file_hashtags(&f.id, &tags).await?;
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
    let brain = new_brain(&s).await;
    let f = file(&brain, "written-meanwhile", Vec::new());
    s.create_file(&f).await.unwrap();
    let mut holder = s.pool().begin().await.unwrap();
    sqlx::query("LOCK TABLE brain_hashtags IN ROW EXCLUSIVE MODE")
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
    tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        s.set_file_hashtags(&f.id, &["meanwhile".to_owned()]),
    )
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
        provider: "anthropic".into(),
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

async fn new_brain(s: &PgStore) -> BrainRecord {
    let brain = BrainRecord {
        id: id("b"),
        automation_id: id("au"),
        embedding_provider: "openai".into(),
        embedding_model: "m".into(),
        embedding_dimension: 3,
        created_at: now(),
        updated_at: now(),
    };
    s.create_brain(&brain).await.unwrap();
    brain
}

fn file(brain: &BrainRecord, title: &str, embedding: Vec<f32>) -> BrainFile {
    BrainFile {
        id: id("f"),
        brain_id: brain.id.clone(),
        title: title.into(),
        content: format!("content of {title}"),
        embedding,
        cluster_id: Some(2),
        created_at: now(),
        updated_at: now(),
        created_by: "agent".into(),
    }
}

#[tokio::test]
async fn brain_crud() {
    let s = store().await;
    let brain = new_brain(&s).await;
    assert_eq!(s.get_brain(&brain.id).await.unwrap(), brain);
    assert_eq!(
        s.get_brain_by_automation(&brain.automation_id)
            .await
            .unwrap(),
        brain
    );

    let mut changed = brain.clone();
    changed.embedding_model = "other".into();
    changed.embedding_dimension = 8;
    s.update_brain(&changed).await.unwrap();
    let got = s.get_brain(&brain.id).await.unwrap();
    assert_eq!(
        (got.embedding_model.as_str(), got.embedding_dimension),
        ("other", 8)
    );

    s.delete_brain(&brain.id).await.unwrap();
    assert!(is_not_found(s.get_brain(&brain.id).await));
}

#[tokio::test]
async fn brain_files_archive_and_hard_delete() {
    let s = store().await;
    let brain = new_brain(&s).await;
    let f = file(&brain, "alpha", vec![1.0, 0.0, 0.0]);
    s.create_file(&f).await.unwrap();

    let mut got = s.get_file(&f.id).await.unwrap();
    assert_eq!(got.title, "alpha");
    assert_eq!(got.cluster_id, Some(2));
    assert!(got.embedding.is_empty(), "embedding is not read back");
    got.content = "new".into();
    got.cluster_id = None;
    s.update_file(&got).await.unwrap();
    assert_eq!(s.get_file(&f.id).await.unwrap().content, "new");
    assert_eq!(s.list_files(&brain.id).await.unwrap().len(), 1);

    s.delete_file(&f.id).await.unwrap();
    assert!(is_not_found(s.get_file(&f.id).await));
    assert!(s.list_files(&brain.id).await.unwrap().is_empty());
    let expired = s
        .list_expired_archived_files(Utc::now() + Duration::seconds(5))
        .await
        .unwrap();
    assert!(expired.iter().any(|x| x.id == f.id));
    let not_yet = s
        .list_expired_archived_files(Utc::now() - Duration::days(1))
        .await
        .unwrap();
    assert!(!not_yet.iter().any(|x| x.id == f.id));

    s.hard_delete_file(&f.id).await.unwrap();
    let expired = s
        .list_expired_archived_files(Utc::now() + Duration::seconds(5))
        .await
        .unwrap();
    assert!(!expired.iter().any(|x| x.id == f.id));
}

#[tokio::test]
async fn search_by_embedding_orders_by_similarity() {
    let s = store().await;
    let brain = new_brain(&s).await;
    let near = file(&brain, "near", vec![1.0, 0.0, 0.0]);
    let far = file(&brain, "far", vec![0.0, 1.0, 0.0]);
    let none = file(&brain, "none", Vec::new());
    let archived = file(&brain, "archived", vec![1.0, 0.0, 0.0]);
    for f in [&near, &far, &none, &archived] {
        s.create_file(f).await.unwrap();
    }
    s.delete_file(&archived.id).await.unwrap();

    let hits = s
        .search_by_embedding(&brain.id, &[1.0, 0.0, 0.0], 10)
        .await
        .unwrap();
    let titles: Vec<_> = hits.iter().map(|h| h.file.title.as_str()).collect();
    assert_eq!(titles, ["near", "far"]);
    assert!((hits[0].score - 1.0).abs() < 1e-6);
    assert!(hits[1].score.abs() < 1e-6);
    let one = s
        .search_by_embedding(&brain.id, &[1.0, 0.0, 0.0], 1)
        .await
        .unwrap();
    assert_eq!(one.len(), 1);
}

#[tokio::test]
async fn hashtags_are_replaced_atomically() {
    let s = store().await;
    let brain = new_brain(&s).await;
    let a = file(&brain, "a", Vec::new());
    let b = file(&brain, "b", Vec::new());
    s.create_file(&a).await.unwrap();
    s.create_file(&b).await.unwrap();

    let tags = |v: &[&str]| v.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    s.set_file_hashtags(&a.id, &tags(&["x", "y", "x"]))
        .await
        .unwrap();
    s.set_file_hashtags(&b.id, &tags(&["y", "z"]))
        .await
        .unwrap();
    assert_eq!(s.get_file_hashtags(&a.id).await.unwrap(), tags(&["x", "y"]));
    assert_eq!(
        s.list_hashtags(&brain.id).await.unwrap(),
        tags(&["x", "y", "z"])
    );

    s.set_file_hashtags(&a.id, &tags(&["q"])).await.unwrap();
    assert_eq!(s.get_file_hashtags(&a.id).await.unwrap(), tags(&["q"]));
    s.delete_file(&b.id).await.unwrap();
    assert_eq!(s.list_hashtags(&brain.id).await.unwrap(), tags(&["q"]));
}

#[tokio::test]
async fn links_graph_and_title_resolution() {
    let s = store().await;
    let brain = new_brain(&s).await;
    let a = file(&brain, "A", Vec::new());
    let b = file(&brain, "B", Vec::new());
    let c = file(&brain, "C", Vec::new());
    for f in [&a, &b, &c] {
        s.create_file(f).await.unwrap();
    }
    s.set_file_links(&a.id, &[b.id.clone(), c.id.clone(), b.id.clone()])
        .await
        .unwrap();
    assert_eq!(s.get_file_links(&brain.id).await.unwrap().len(), 2);
    s.set_file_links(&a.id, std::slice::from_ref(&b.id))
        .await
        .unwrap();
    assert_eq!(
        s.get_file_links(&brain.id).await.unwrap(),
        [BrainLink {
            source_file_id: a.id.clone(),
            target_file_id: b.id.clone()
        }]
    );

    let graph = BrainGraph {
        brain_id: brain.id.clone(),
        clusters: vec![GraphCluster {
            id: 1,
            color: "#fff".into(),
            label: "l".into(),
        }],
        nodes: vec![GraphNode {
            file_id: a.id.clone(),
            title: "A".into(),
            x: 1.5,
            y: -2.0,
            cluster_id: 1,
            hashtags: vec!["t".into()],
        }],
        links: Vec::new(),
        computed_at: now(),
    };
    s.save_graph(&graph).await.unwrap();
    let got = s.get_graph(&brain.id).await.unwrap();
    assert_eq!(got.clusters, graph.clusters);
    assert_eq!(got.nodes, graph.nodes);
    assert_eq!(got.computed_at, graph.computed_at);
    assert_eq!(got.links.len(), 1);

    let mut newer = graph.clone();
    newer.nodes.clear();
    s.save_graph(&newer).await.unwrap();
    assert!(s.get_graph(&brain.id).await.unwrap().nodes.is_empty());
    assert!(is_not_found(s.get_graph("missing").await));

    let titles = ["A".to_owned(), "C".to_owned(), "nope".to_owned()];
    let resolved = s
        .resolve_file_ids_by_title(&brain.id, &titles)
        .await
        .unwrap();
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved["A"], a.id);
    assert_eq!(resolved["C"], c.id);
    assert!(
        s.resolve_file_ids_by_title(&brain.id, &[])
            .await
            .unwrap()
            .is_empty()
    );

    s.delete_file(&c.id).await.unwrap();
    assert_eq!(
        s.resolve_file_ids_by_title(&brain.id, &titles)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn dream_proposals() {
    let s = store().await;
    let brain = new_brain(&s).await;
    let older = DreamProposal {
        id: id("d"),
        brain_id: brain.id.clone(),
        snapshot: r#"{"files":1}"#.into(),
        changes: r#"[{"action":"delete","file_id":"x","reason":"dup"}]"#.into(),
        summary: "old".into(),
        status: DreamProposalStatus::Pending,
        created_at: now() - Duration::seconds(10),
        ..DreamProposal::default()
    };
    let newer = DreamProposal {
        id: id("d"),
        summary: "new".into(),
        created_at: now(),
        ..older.clone()
    };
    s.create_dream_proposal(&older).await.unwrap();
    s.create_dream_proposal(&newer).await.unwrap();

    let got = s.get_dream_proposal(&older.id).await.unwrap();
    assert_eq!(got.summary, "old");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&got.changes).unwrap(),
        serde_json::from_str::<serde_json::Value>(&older.changes).unwrap()
    );
    assert!(got.resolved_at.is_none());

    let listed = s.list_dream_proposals(&brain.id).await.unwrap();
    let order: Vec<_> = listed.iter().map(|p| p.summary.as_str()).collect();
    assert_eq!(order, ["new", "old"]);
    assert!(listed[0].changes.is_empty(), "list omits blobs, as in Go");

    s.update_dream_proposal_status(&older.id, DreamProposalStatus::Approved, "user-1")
        .await
        .unwrap();
    let got = s.get_dream_proposal(&older.id).await.unwrap();
    assert_eq!(got.status, DreamProposalStatus::Approved);
    assert_eq!(got.resolved_by, "user-1");
    assert!(got.resolved_at.is_some());
    assert!(is_not_found(s.get_dream_proposal("missing").await));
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
