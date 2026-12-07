use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode, header};
use chrono::Utc;
use fb_sdk::{
    AgentRecord, AppRecord, AutomationRecord, CompletionRequest, CompletionResponse, Model, Plugin,
    ProviderPlugin, StreamResponse, UserRecord,
};
use mockall::predicate::eq;
use rstest::rstest;
use serde_json::{Map, Value, json};

use super::fakes::{Options, TestApp};
use super::github::Logs;
use crate::ports::{DispatchRequest, MockTaskDispatcher, MockTaskTokenResolver, RunOptions};

fn secret_box() -> Arc<fb_crypto::SecretBox> {
    Arc::new(fb_crypto::SecretBox::new(&[7u8; 32]).unwrap())
}

async fn registry_with_tools() -> Arc<fb_plugins::Registry> {
    let registry = Arc::new(fb_plugins::Registry::new());
    registry
        .load_builtins(&fb_config::Config::defaults())
        .await
        .unwrap();
    registry
}

struct FakeProvider;

#[async_trait]
impl Plugin for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }
    fn version(&self) -> &str {
        "1.0.0"
    }
    async fn init(&self, _config: Map<String, Value>) -> fb_sdk::Result<()> {
        Ok(())
    }
    async fn shutdown(&self) -> fb_sdk::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl ProviderPlugin for FakeProvider {
    fn models(&self) -> Vec<Model> {
        vec![Model {
            id: "m1".into(),
            name: "Model 1".into(),
            ..Model::default()
        }]
    }
    async fn stream(&self, _req: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
        Err(fb_sdk::Error::other("unused"))
    }
    async fn complete(&self, _req: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
        Err(fb_sdk::Error::other("unused"))
    }
}

#[tokio::test]
async fn health_endpoints() {
    let app = TestApp::new();
    for (path, body) in [("/healthz", "ok"), ("/readyz", "ready")] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert_eq!(reply.text(), body);
        assert_eq!(
            reply.headers[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
    }
}

#[tokio::test]
async fn cors_headers_on_every_response() {
    let app = TestApp::new();
    for reply in [
        app.get("/healthz").await,
        app.get("/nope").await,
        app.get("/api/v1/tasks/missing").await,
    ] {
        assert_eq!(reply.headers["access-control-allow-origin"], "*");
        assert_eq!(
            reply.headers["access-control-allow-methods"],
            "GET, POST, PUT, DELETE, OPTIONS"
        );
        assert_eq!(
            reply.headers["access-control-allow-headers"],
            "Content-Type, Authorization"
        );
    }
}

#[tokio::test]
async fn every_answer_carries_a_request_id_that_the_server_log_repeats() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = TestApp::new();
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);

    let first = app.get("/api/v1/apps").await;
    let second = app.get("/api/v1/apps").await;

    let id = first.headers["x-request-id"].to_str().unwrap().to_owned();
    assert_eq!(id.len(), 32, "{id}");
    assert_ne!(id, second.headers["x-request-id"]);
    assert_eq!(
        first.headers["access-control-expose-headers"],
        "x-request-id"
    );
    assert_eq!(first.error(), "failed to list apps: database is down");
    let text = logs.text();
    let line = text
        .lines()
        .find(|line| line.contains(&id) && line.contains("ERROR"))
        .unwrap_or_else(|| panic!("no error line for {id} in {text}"));
    assert!(line.contains("failed to list apps"), "{line}");
    assert!(line.contains("database is down"), "{line}");
    assert!(line.contains("/api/v1/apps"), "{line}");
}

#[rstest]
#[case::caller("/api/v1/tasks")]
#[case::manager("/api/v1/github/apps")]
#[tokio::test]
async fn an_authorization_header_that_is_not_ascii_is_a_400_that_says_why(#[case] path: &str) {
    let app = TestApp::new();
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(
            header::AUTHORIZATION,
            HeaderValue::from_bytes("Bearer t\u{f6}ken".as_bytes()).unwrap(),
        )
        .body(Body::empty())
        .unwrap();
    let reply = app.send(request).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{path}");
    assert_eq!(
        reply.error(),
        "the Authorization header must be visible ASCII (failed to convert header to a str)"
    );
}

#[tokio::test]
async fn options_is_answered_200_without_routing() {
    let app = TestApp::new();
    for path in ["/api/v1/tasks", "/healthz", "/anything/at/all"] {
        let reply = app.request(Method::OPTIONS, path, None, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.body.is_empty());
        assert_eq!(reply.headers["access-control-allow-origin"], "*");
    }
}

#[tokio::test]
async fn unknown_paths_and_methods_answer_like_servemux() {
    let app = TestApp::new();
    let reply = app.get("/definitely/not/here").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.text(), "404 page not found\n");
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );

    let reply = app.post("/healthz", "").await;
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reply.text(), "Method Not Allowed\n");
    assert!(reply.headers.contains_key(header::ALLOW));

    let reply = app.get("/api/v1/nothing").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn json_bodies_are_html_escaped_and_newline_terminated() {
    let app = TestApp::new();
    let reply = app.post("/api/v1/apps", r#"{"name":"<b>&co</b>"}"#).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert!(reply.body.ends_with(b"\n"));
    assert!(
        reply
            .text()
            .contains("\\u003cb\\u003e\\u0026co\\u003c/b\\u003e")
    );
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
}

#[tokio::test]
async fn small_maps_have_sorted_keys() {
    let app = TestApp::new();
    let reply = app.post("/api/v1/tasks", r#"{"prompt":"hi"}"#).await;
    let text = reply.text();
    let status = text.find("\"status\"").unwrap();
    let task_id = text.find("\"task_id\"").unwrap();
    assert!(status < task_id, "{text}");
}

#[tokio::test]
async fn caller_identity_follows_the_authorization_header() {
    let mut tokens = MockTaskTokenResolver::new();
    tokens
        .expect_resolve()
        .with(eq("fbtask_good"))
        .returning(|_| Ok(Some("owner-1".to_owned())));
    tokens
        .expect_resolve()
        .with(eq("fbtask_bad"))
        .returning(|_| Ok(None));
    let app = TestApp::with(Options {
        task_tokens: Some(Arc::new(tokens)),
        ..Options::default()
    });
    for (auth, want_user) in [
        (None, "anonymous"),
        (Some("Basic abc"), "anonymous"),
        (Some("Bearer anything"), "authenticated-user"),
        (Some("Bearer fbtask_good"), "owner-1"),
    ] {
        let reply = app
            .request(
                Method::POST,
                "/api/v1/tasks",
                auth,
                Some(r#"{"prompt":"p"}"#),
            )
            .await;
        assert_eq!(reply.status, StatusCode::ACCEPTED, "{auth:?}");
        let id = reply.json()["task_id"].as_str().unwrap().to_owned();
        let stored = app
            .store
            .lock()
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .unwrap();
        assert_eq!(stored.user_id, want_user, "{auth:?}");
    }

    for (method, path) in [
        (Method::GET, "/api/v1/tasks"),
        (Method::POST, "/api/v1/tasks"),
        (Method::GET, "/api/v1/agents"),
        (Method::GET, "/api/v1/agents/x"),
        (Method::DELETE, "/api/v1/agents/x"),
        (Method::GET, "/api/v1/apps"),
    ] {
        let reply = app
            .request(method.clone(), path, Some("Bearer fbtask_bad"), Some("{}"))
            .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(reply.json(), json!({"error": "invalid token"}));
    }
}

#[tokio::test]
async fn task_token_without_a_resolver_is_invalid() {
    let app = TestApp::new();
    let reply = app
        .request(Method::GET, "/api/v1/tasks", Some("Bearer fbtask_x"), None)
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn task_token_resolver_failure_is_a_500_that_says_why() {
    let mut tokens = MockTaskTokenResolver::new();
    tokens
        .expect_resolve()
        .returning(|_| Err("database is down".into()));
    let app = TestApp::with(Options {
        task_tokens: Some(Arc::new(tokens)),
        ..Options::default()
    });
    let reply = app
        .request(Method::GET, "/api/v1/tasks", Some("Bearer fbtask_x"), None)
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to check the task token: database is down"
    );
}

#[tokio::test]
async fn create_task_validates_the_body() {
    let app = TestApp::new();
    let cases = [
        (
            "{bad",
            "invalid request body: key must be a string at line 1 column 2",
        ),
        (
            "",
            "invalid request body: EOF while parsing a value at line 1 column 0",
        ),
        (
            r#"{"prompt": 5}"#,
            "invalid request body: invalid type: integer `5`, expected a string at line 1 column 12",
        ),
        (r#"{"prompt":""}"#, "prompt is required"),
        (r#"{"model":"x"}"#, "prompt is required"),
        ("null", "prompt is required"),
    ];
    for (body, want) in cases {
        let reply = app.post("/api/v1/tasks", body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.error(), want, "{body}");
    }
    assert!(app.store.lock().tasks.is_empty());
}

#[tokio::test]
async fn create_task_records_it_and_hands_it_to_the_dispatcher() {
    let mut dispatcher = MockTaskDispatcher::new();
    dispatcher
        .expect_dispatch()
        .withf(|req: &DispatchRequest| {
            req.user_id == "authenticated-user"
                && req.audience == "tok:abc"
                && req.options
                    == RunOptions {
                        memory_mb: 512,
                        vcpus: 2,
                        timeout: Some(std::time::Duration::from_secs(90)),
                        network_access: true,
                    }
        })
        .times(1)
        .return_const(());
    let app = TestApp::with(Options {
        dispatcher: Some(Arc::new(dispatcher)),
        ..Options::default()
    });
    let reply = app
        .request(
            Method::POST,
            "/api/v1/tasks",
            Some("Bearer abc"),
            Some(
                r#"{"prompt":"do it","provider":"p","model":"m","timeout":"1m30s",
                    "memory_mb":512,"vcpus":2,"network_access":true,"ignored":1}"#,
            ),
        )
        .await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let body = reply.json();
    assert_eq!(body["status"], "running");
    let id = body["task_id"].as_str().unwrap();
    assert_eq!(id.len(), 36);

    let stored = app.store.lock().tasks[0].clone();
    assert_eq!(stored.id, id);
    assert_eq!(stored.prompt, "do it");
    assert_eq!(stored.provider, "p");
    assert_eq!(stored.model, "m");
    assert_eq!(stored.status, fb_sdk::TaskStatus::Pending);
}

#[rstest]
#[case::empty("")]
#[case::zero("0")]
#[case::zero_with_a_unit("0s")]
#[tokio::test]
async fn create_task_without_a_timeout_uses_the_default(#[case] timeout: &str) {
    let mut dispatcher = MockTaskDispatcher::new();
    dispatcher
        .expect_dispatch()
        .withf(|req| req.options.timeout.is_none())
        .times(1)
        .return_const(());
    let app = TestApp::with(Options {
        dispatcher: Some(Arc::new(dispatcher)),
        ..Options::default()
    });
    let body = json!({"prompt": "p", "timeout": timeout}).to_string();
    let reply = app.post("/api/v1/tasks", &body).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED, "{timeout:?}");
}

#[rstest]
#[case::no_unit("90", "time: missing unit in duration \"90\"")]
#[case::words("soon", "time: invalid duration \"soon\"")]
#[case::negative("-5m", "negative duration \"-5m\" is not supported")]
#[tokio::test]
async fn create_task_refuses_a_timeout_that_is_not_a_duration(
    #[case] timeout: &str,
    #[case] reason: &str,
) {
    let mut dispatcher = MockTaskDispatcher::new();
    dispatcher.expect_dispatch().never();
    let app = TestApp::with(Options {
        dispatcher: Some(Arc::new(dispatcher)),
        ..Options::default()
    });
    let body = json!({"prompt": "p", "timeout": timeout}).to_string();
    let reply = app.post("/api/v1/tasks", &body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{timeout:?}");
    assert_eq!(
        reply.error(),
        format!("timeout must be a duration such as \"90s\" or \"5m\": {reason}")
    );
    assert!(app.store.lock().tasks.is_empty());
}

#[tokio::test]
async fn create_task_without_dispatcher_leaves_it_pending_for_workers() {
    let app = TestApp::new();
    let reply = app.post("/api/v1/tasks", r#"{"prompt":"p"}"#).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    assert_eq!(app.store.lock().tasks.len(), 1);
}

#[tokio::test]
async fn create_task_store_failure_is_500_and_nothing_runs() {
    let mut dispatcher = MockTaskDispatcher::new();
    dispatcher.expect_dispatch().never();
    let app = TestApp::with(Options {
        dispatcher: Some(Arc::new(dispatcher)),
        ..Options::default()
    });
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = app.post("/api/v1/tasks", r#"{"prompt":"p"}"#).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(reply.error(), "failed to create task: database is down");
}

#[tokio::test]
async fn get_task_found_missing_and_failing() {
    let app = TestApp::new();
    app.store.lock().tasks.push(fb_sdk::TaskRecord {
        id: "t1".into(),
        prompt: "hello".into(),
        status: fb_sdk::TaskStatus::Completed,
        result: "done".into(),
        created_at: Utc::now(),
        ..Default::default()
    });
    let reply = app.get("/api/v1/tasks/t1").await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    assert_eq!(body["id"], "t1");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["result"], "done");

    let reply = app.get("/api/v1/tasks/nope").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "task not found");

    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = app.get("/api/v1/tasks/t1").await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn cancel_task_is_the_go_stub() {
    let app = TestApp::new();
    let reply = app.delete("/api/v1/tasks/t9").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!({"task_id": "t9", "status": "canceled"}));
}

#[tokio::test]
async fn list_tasks_filters_by_caller_and_limits_to_50() {
    let app = TestApp::new();
    for (id, user) in [("a", "authenticated-user"), ("b", "someone-else")] {
        app.store.lock().tasks.push(fb_sdk::TaskRecord {
            id: id.into(),
            user_id: user.into(),
            created_at: Utc::now(),
            ..Default::default()
        });
    }
    let reply = app
        .request(Method::GET, "/api/v1/tasks", Some("Bearer t"), None)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let ids: Vec<_> = reply
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].clone())
        .collect();
    assert_eq!(ids, [json!("a")]);
    let filter = app.store.lock().task_filters[0].clone();
    assert_eq!(filter.limit, 50);
    assert_eq!(filter.user_id.as_deref(), Some("authenticated-user"));

    let empty = app.get("/api/v1/tasks").await;
    assert_eq!(empty.json(), json!([]));
}

#[tokio::test]
async fn sessions_list_get_and_message() {
    let app = TestApp::new();
    app.store.lock().sessions.push(fb_sdk::SessionRecord {
        id: "s1".into(),
        user_id: "authenticated-user".into(),
        provider: "p".into(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
        ..Default::default()
    });
    let list = app
        .request(Method::GET, "/api/v1/sessions", Some("Bearer t"), None)
        .await;
    assert_eq!(list.json().as_array().unwrap().len(), 1);
    assert_eq!(app.get("/api/v1/sessions/s1").await.json()["id"], "s1");
    let missing = app.get("/api/v1/sessions/zz").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.error(), "session not found");

    let sent = app
        .post("/api/v1/sessions/s1/message", r#"{"text":"hi"}"#)
        .await;
    assert_eq!(sent.status, StatusCode::ACCEPTED);
    assert_eq!(sent.json(), json!({"status": "sent"}));
    let bad = app.post("/api/v1/sessions/s1/message", "nope").await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad.error(),
        "invalid request body: expected ident at line 1 column 2"
    );
}

#[tokio::test]
async fn lists_providers_and_tools_from_the_registry() {
    let registry = registry_with_tools().await;
    registry.register_provider(Arc::new(FakeProvider));
    let app = TestApp::with(Options {
        registry: Some(registry),
        ..Options::default()
    });
    let providers = app.get("/api/v1/providers").await.json();
    assert_eq!(providers[0]["name"], "fake");
    assert_eq!(providers[0]["type"], "provider");
    assert_eq!(providers[0]["builtin"], true);
    assert_eq!(providers[0]["models"][0]["id"], "m1");

    let tools = app.get("/api/v1/tools").await.json();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"bash"), "{names:?}");
    assert!(tools[0].get("input_schema").is_some());
}

#[tokio::test]
async fn create_provider_validations() {
    let no_key = TestApp::new();
    let reply = no_key
        .post("/api/v1/providers", r#"{"type":"ollama"}"#)
        .await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.error(), "encryption key not configured");

    let app = TestApp::with(Options {
        secret_box: Some(secret_box()),
        ..Options::default()
    });
    let cases = [
        (
            "{bad",
            "invalid request body: key must be a string at line 1 column 2",
        ),
        (r#"{"type":"  "}"#, "type is required"),
        (r#"{}"#, "type is required"),
        (r#"{"type":"nope"}"#, "unknown provider type \"nope\""),
        (
            r#"{"type":"anthropic-api","config":{"api_key":"wrong-prefix"}}"#,
            "invalid provider config: ",
        ),
    ];
    for (body, want) in cases {
        let reply = app.post("/api/v1/providers", body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert!(reply.error().starts_with(want), "{body}: {}", reply.error());
    }
    assert!(app.store.lock().providers.is_empty());
}

#[tokio::test]
async fn provider_lifecycle_create_conflict_delete() {
    let secrets = secret_box();
    let app = TestApp::with(Options {
        secret_box: Some(secrets.clone()),
        ..Options::default()
    });

    let created = app
        .post("/api/v1/providers", r#"{"type":"ollama","config":{}}"#)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let body = created.json();
    assert_eq!(body["name"], "Ollama");
    assert_eq!(body["type"], "provider");
    assert_eq!(body["provider_type"], "ollama");
    let id = body["id"].as_str().unwrap().to_owned();

    let stored = app.store.lock().providers[0].clone();
    assert_eq!(stored.id, id);
    assert_eq!(secrets.decrypt(&stored.config_encrypted).unwrap(), b"{}");
    assert!(app.registry.get_provider("Ollama").is_ok());
    let listed = app.get("/api/v1/providers").await.json();
    assert_eq!(listed[0]["id"], id.as_str());

    let again = app.post("/api/v1/providers", r#"{"type":"ollama"}"#).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(
        again.error(),
        "provider type \"ollama\" is already configured"
    );

    let deleted = app.delete(&format!("/api/v1/providers/{id}")).await;
    assert_eq!(deleted.status, StatusCode::OK);
    assert_eq!(deleted.json(), json!({"id": id, "status": "deleted"}));
    assert!(app.registry.get_provider("Ollama").is_err());
    assert!(app.store.lock().providers.is_empty());

    let missing = app.delete("/api/v1/providers/zzz").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.error(), "provider not found");
}

#[tokio::test]
async fn create_provider_conflicts_with_a_builtin_of_the_same_label() {
    let registry = Arc::new(fb_plugins::Registry::new());
    let builtin = fb_plugins::new_provider("ollama").unwrap();
    builtin.init(Map::new()).await.unwrap();
    struct Renamed(Arc<dyn ProviderPlugin>);
    #[async_trait]
    impl Plugin for Renamed {
        fn name(&self) -> &str {
            "Ollama"
        }
        fn version(&self) -> &str {
            "1"
        }
        async fn init(&self, c: Map<String, Value>) -> fb_sdk::Result<()> {
            self.0.init(c).await
        }
        async fn shutdown(&self) -> fb_sdk::Result<()> {
            Ok(())
        }
    }
    #[async_trait]
    impl ProviderPlugin for Renamed {
        fn models(&self) -> Vec<Model> {
            Vec::new()
        }
        async fn stream(&self, r: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
            self.0.stream(r).await
        }
        async fn complete(&self, r: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
            self.0.complete(r).await
        }
    }
    registry.register_provider(Arc::new(Renamed(builtin)));
    let app = TestApp::with(Options {
        secret_box: Some(secret_box()),
        registry: Some(registry),
        ..Options::default()
    });
    let reply = app.post("/api/v1/providers", r#"{"type":"ollama"}"#).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "provider \"Ollama\" already in use");
}

#[tokio::test]
async fn create_provider_store_failure_is_500() {
    let app = TestApp::with(Options {
        secret_box: Some(secret_box()),
        ..Options::default()
    });
    app.store
        .fail_create_provider
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = app.post("/api/v1/providers", r#"{"type":"ollama"}"#).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(reply.error(), "save provider: insert failed");
    assert!(app.registry.get_provider("Ollama").is_err());
}

#[tokio::test]
async fn apps_crud() {
    let app = TestApp::new();
    let reply = app.post("/api/v1/apps", "{bad").await;
    assert_eq!(
        reply.error(),
        "invalid request body: key must be a string at line 1 column 2"
    );
    let reply = app.post("/api/v1/apps", r#"{"description":"d"}"#).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), "name is required");

    let created = app
        .request(
            Method::POST,
            "/api/v1/apps",
            Some("Bearer t"),
            Some(r#"{"name":"A"}"#),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let body = created.json();
    assert_eq!(body["sharing"], "personal");
    assert_eq!(body["status"], "draft");
    assert_eq!(body["tools"], "[]");
    assert_eq!(body["config"], "{}");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["created_by"], "authenticated-user");
    let id = body["id"].as_str().unwrap().to_owned();

    let list = app
        .request(Method::GET, "/api/v1/apps", Some("Bearer t"), None)
        .await;
    assert_eq!(list.json().as_array().unwrap().len(), 1);
    assert_eq!(app.get("/api/v1/apps").await.json(), json!([]));

    let missing = app.put("/api/v1/apps/zz", "{}").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.error(), "app not found");
    let bad = app.put(&format!("/api/v1/apps/{id}"), "{bad").await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);

    let updated = app
        .put(
            &format!("/api/v1/apps/{id}"),
            r#"{"name":"B","status":"running","enabled":false,"url":"http://x"}"#,
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK);
    let body = updated.json();
    assert_eq!(body["name"], "B");
    assert_eq!(body["status"], "running");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["sharing"], "personal", "untouched fields stay");

    assert_eq!(
        app.get(&format!("/api/v1/apps/{id}")).await.json()["name"],
        "B"
    );
    let deleted = app.delete(&format!("/api/v1/apps/{id}")).await;
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    assert_eq!(
        app.get(&format!("/api/v1/apps/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn app_store_failures_are_500() {
    let app = TestApp::new();
    app.store.lock().apps.push(AppRecord {
        id: "a1".into(),
        ..Default::default()
    });
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    for (reply, want) in [
        (
            app.get("/api/v1/apps").await,
            "failed to list apps: database is down",
        ),
        (
            app.post("/api/v1/apps", r#"{"name":"x"}"#).await,
            "failed to create app: database is down",
        ),
        (
            app.delete("/api/v1/apps/a1").await,
            "failed to delete app: database is down",
        ),
    ] {
        assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(reply.error(), want);
    }
}

async fn agents_app() -> TestApp {
    let registry = registry_with_tools().await;
    registry.register_provider(Arc::new(FakeProvider));
    TestApp::with(Options {
        registry: Some(registry),
        ..Options::default()
    })
}

#[tokio::test]
async fn create_agent_validation_matrix() {
    let app = agents_app().await;
    let cases = [
        (
            "{bad",
            "invalid request body: key must be a string at line 1 column 2",
        ),
        (r#"{"name":"  "}"#, "name is required"),
        (
            r#"{"name":"a","sharing":"world"}"#,
            "invalid sharing \"world\"",
        ),
        (
            r#"{"name":"a","sharing":"team"}"#,
            "team_id is required when sharing is team",
        ),
        (
            r#"{"name":"a","provider":"ghost"}"#,
            "provider \"ghost\" is not configured",
        ),
        (
            r#"{"name":"a","provider":"fake","model":"zz"}"#,
            "model \"zz\" is not available on provider \"fake\"",
        ),
        (
            r#"{"name":"a","tools":"not json"}"#,
            "tools must be a JSON array of strings: expected ident at line 1 column 2",
        ),
        (
            r#"{"name":"a","tools":"[1]"}"#,
            "tools must be a JSON array of strings: invalid type: integer `1`, expected a string at line 1 column 2",
        ),
        (
            r#"{"name":"a","tools":"[\"ghost\"]"}"#,
            "tool \"ghost\" is not registered",
        ),
    ];
    for (body, want) in cases {
        let reply = app.post("/api/v1/agents", body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.error(), want, "{body}");
    }
    assert!(app.store.lock().agents.is_empty());
}

#[tokio::test]
async fn agent_crud_and_revalidation_on_update() {
    let app = agents_app().await;
    let created = app
        .request(
            Method::POST,
            "/api/v1/agents",
            Some("Bearer t"),
            Some(r#"{"name":"  Helper  ","provider":"fake","model":"m1","tools":"[\"bash\"]"}"#),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let body = created.json();
    assert_eq!(body["name"], "Helper");
    assert_eq!(body["sharing"], "personal");
    assert_eq!(body["created_by"], "authenticated-user");
    let id = body["id"].as_str().unwrap().to_owned();

    let bare = app.post("/api/v1/agents", r#"{"name":"bare"}"#).await;
    assert_eq!(bare.json()["tools"], "[]");

    let list = app.get("/api/v1/agents").await;
    assert_eq!(list.json().as_array().unwrap().len(), 2);
    assert_eq!(app.store.lock().agent_filters[0].limit, 100);

    let path = format!("/api/v1/agents/{id}");
    assert_eq!(app.get(&path).await.json()["id"], id.as_str());
    assert_eq!(
        app.get("/api/v1/agents/zz").await.error(),
        "agent not found"
    );

    let cases = [
        (r#"{"name":" "}"#, "name cannot be empty"),
        (r#"{"sharing":"nope"}"#, "invalid sharing \"nope\""),
        (
            r#"{"sharing":"team"}"#,
            "team_id is required when sharing is team",
        ),
        (
            r#"{"model":"other"}"#,
            "model \"other\" is not available on provider \"fake\"",
        ),
        (
            r#"{"tools":"[\"ghost\"]"}"#,
            "tool \"ghost\" is not registered",
        ),
    ];
    for (body, want) in cases {
        let reply = app.put(&path, body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.error(), want, "{body}");
    }

    let updated = app
        .put(
            &path,
            r#"{"name":"Renamed","sharing":"team","team_id":"t1","system_prompt":"be nice"}"#,
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK);
    let body = updated.json();
    assert_eq!(body["name"], "Renamed");
    assert_eq!(body["team_id"], "t1");
    assert_eq!(body["system_prompt"], "be nice");
    assert_eq!(body["provider"], "fake");

    let deleted = app.delete(&path).await;
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    assert_eq!(
        app.put("/api/v1/agents/zz", "{}").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn agent_store_failures_are_500() {
    let app = agents_app().await;
    app.store.lock().agents.push(AgentRecord {
        id: "a".into(),
        name: "n".into(),
        sharing: "personal".into(),
        tools: "[]".into(),
        ..Default::default()
    });
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        app.get("/api/v1/agents").await.error(),
        "failed to list agents: database is down"
    );
    assert_eq!(
        app.post("/api/v1/agents", r#"{"name":"x"}"#).await.error(),
        "failed to create agent: database is down"
    );
    assert_eq!(
        app.delete("/api/v1/agents/a").await.error(),
        "failed to delete agent: database is down"
    );
}

#[tokio::test]
async fn automations_crud_and_yaml() {
    let app = TestApp::new();
    assert_eq!(
        app.post("/api/v1/automations", "{}").await.error(),
        "name is required"
    );
    assert_eq!(
        app.post("/api/v1/automations", "[").await.error(),
        "invalid request body: EOF while parsing a list at line 1 column 1"
    );

    let created = app
        .post(
            "/api/v1/automations",
            &json!({
                "name": "Nightly",
                "nodes": json!([{"id":"t","type":"trigger","position":{"x":1,"y":2},
                                 "data":{"triggerType":"schedule","cron":"0 2 * * *"}}]).to_string(),
            })
            .to_string(),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let body = created.json();
    assert_eq!(body["trigger"], "{}");
    assert_eq!(body["edges"], "[]");
    assert_eq!(body["sharing"], "personal");
    assert_eq!(body["enabled"], true);
    let id = body["id"].as_str().unwrap().to_owned();

    let yaml = app.get(&format!("/api/v1/automations/{id}/yaml")).await;
    assert_eq!(yaml.status, StatusCode::OK);
    assert_eq!(
        yaml.headers[header::CONTENT_TYPE],
        "application/yaml; charset=utf-8"
    );
    assert_eq!(
        yaml.text(),
        "name: Nightly\nsharing: personal\nenabled: true\ntrigger:\n  cron: 0 2 * * *\n  type: schedule\n\
         nodes:\n  - id: t\n    type: trigger\n    position: [1, 2]\n    data:\n      cron: 0 2 * * *\n      triggerType: schedule\nedges: []\n"
    );

    let updated = app
        .put(
            &format!("/api/v1/automations/{id}"),
            r#"{"enabled":false,"name":"N2"}"#,
        )
        .await;
    assert_eq!(updated.json()["enabled"], false);
    assert_eq!(updated.json()["name"], "N2");

    let put = app
        .put(&format!("/api/v1/automations/{id}"), r#"{"nodes":"{oops"}"#)
        .await;
    assert_eq!(put.status, StatusCode::OK);
    let broken = app.get(&format!("/api/v1/automations/{id}/yaml")).await;
    assert_eq!(broken.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        broken.error(),
        "failed to serialize automation: parse nodes: invalid type: map, expected a sequence at line 1 column 0"
    );

    assert_eq!(
        app.get("/api/v1/automations/zz").await.error(),
        "automation not found"
    );
    assert_eq!(
        app.get("/api/v1/automations/zz/yaml").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.put("/api/v1/automations/zz", "{}").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/api/v1/automations")
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let listed = app
        .request(Method::GET, "/api/v1/automations", Some("Bearer t"), None)
        .await;
    assert_eq!(listed.json(), json!([]));

    assert_eq!(
        app.delete(&format!("/api/v1/automations/{id}"))
            .await
            .json(),
        json!({"status": "deleted"})
    );
}

#[tokio::test]
async fn automation_store_failures_are_500() {
    let app = TestApp::new();
    app.store.lock().automations.push(AutomationRecord {
        id: "x".into(),
        ..Default::default()
    });
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        app.get("/api/v1/automations").await.error(),
        "failed to list automations: database is down"
    );
    assert_eq!(
        app.post("/api/v1/automations", r#"{"name":"n"}"#)
            .await
            .error(),
        "failed to create automation: database is down"
    );
    assert_eq!(
        app.delete("/api/v1/automations/x").await.error(),
        "failed to delete automation: database is down"
    );
}

fn user(email: &str, password: &str, disabled: bool) -> UserRecord {
    UserRecord {
        id: "u1".into(),
        name: "Ada".into(),
        email: email.into(),
        password_hash: fb_auth::hash_password(password).unwrap(),
        role: "admin".into(),
        disabled,
        ..Default::default()
    }
}

#[tokio::test]
async fn setup_status_reflects_user_count() {
    let app = TestApp::new();
    assert_eq!(
        app.get("/api/v1/setup/status").await.json(),
        json!({"setup_required": true})
    );
    app.store.lock().users.push(user("a@b.c", "pw", false));
    assert_eq!(
        app.get("/api/v1/setup/status").await.json(),
        json!({"setup_required": false})
    );
    app.store
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = app.get("/api/v1/setup/status").await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to check setup status: database is down"
    );
}

#[tokio::test]
async fn setup_creates_the_first_admin_once() {
    let app = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    let full = |setup: &str| {
        json!({"name":"Ada","email":"ada@x.io","password":"pw123456","setup_password":setup})
            .to_string()
    };
    assert_eq!(
        app.post("/api/v1/setup", "{bad").await.error(),
        "invalid request body: key must be a string at line 1 column 2"
    );
    let missing = app.post("/api/v1/setup", r#"{"name":"Ada"}"#).await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        missing.error(),
        "name, email, password, and setup_password are required"
    );
    let wrong = app.post("/api/v1/setup", &full("nope")).await;
    assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    assert_eq!(wrong.error(), "invalid setup password");
    assert!(app.store.lock().users.is_empty());

    let created = app.post("/api/v1/setup", &full("s3cret")).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let body = created.json();
    assert_eq!(body["role"], "admin");
    assert_eq!(body["email"], "ada@x.io");
    assert!(body.get("password_hash").is_none());
    let stored = app.store.lock().users[0].clone();
    assert!(fb_auth::check_password(&stored.password_hash, "pw123456").unwrap());

    let again = app.post("/api/v1/setup", &full("s3cret")).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(
        again.error(),
        "setup already completed \u{2014} users exist"
    );
}

#[tokio::test]
async fn setup_verify_checks_the_first_password_alone() {
    let app = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    let attempt = |setup: &str| json!({ "setup_password": setup }).to_string();

    let malformed = app.post("/api/v1/setup/verify", "{bad").await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);

    let missing = app.post("/api/v1/setup/verify", "{}").await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    assert_eq!(missing.error(), "setup_password is required");

    let wrong = app.post("/api/v1/setup/verify", &attempt("nope")).await;
    assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    assert_eq!(wrong.error(), "invalid setup password");

    let right = app.post("/api/v1/setup/verify", &attempt("s3cret")).await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.text());
    assert_eq!(right.json()["verified"], true);
    assert!(app.store.lock().users.is_empty());
}

#[tokio::test]
async fn setup_verify_is_unavailable_without_the_first_password() {
    for first_password in [None, Some(String::new())] {
        let app = TestApp::with(Options {
            first_password,
            ..Options::default()
        });
        let reply = app
            .post("/api/v1/setup/verify", r#"{"setup_password":"x"}"#)
            .await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            reply.error(),
            "FORGEBOX_FIRST_PASSWORD not set \u{2014} cannot bootstrap"
        );
    }
}

#[tokio::test]
async fn setup_verify_locks_with_a_retry_delay() {
    let app = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    let attempt = |setup: &str| json!({ "setup_password": setup }).to_string();
    for _ in 0..5 {
        let wrong = app.post("/api/v1/setup/verify", &attempt("nope")).await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    }
    let locked = app.post("/api/v1/setup/verify", &attempt("s3cret")).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        locked.error(),
        "too many failed setup attempts \u{2014} try again later"
    );
    assert!(locked.headers.contains_key("retry-after"));
}

#[tokio::test]
async fn setup_verify_and_setup_share_one_failure_budget() {
    let app = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    let verify = |setup: &str| json!({ "setup_password": setup }).to_string();
    let create = |setup: &str| {
        json!({"name":"Ada","email":"ada@x.io","password":"pw123456","setup_password":setup})
            .to_string()
    };
    for _ in 0..3 {
        let wrong = app.post("/api/v1/setup/verify", &verify("nope")).await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    }
    for _ in 0..2 {
        let wrong = app.post("/api/v1/setup", &create("nope")).await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    }
    let locked = app.post("/api/v1/setup", &create("s3cret")).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    let locked = app.post("/api/v1/setup/verify", &verify("s3cret")).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn setup_verify_answers_conflict_before_anything_else() {
    let attempt = |setup: &str| json!({ "setup_password": setup }).to_string();
    for first_password in [Some("s3cret".to_owned()), None] {
        let app = TestApp::with(Options {
            first_password,
            ..Options::default()
        });
        app.store
            .lock()
            .users
            .push(user("ada@x.io", "right", false));
        for given in ["s3cret", "nope"] {
            let reply = app.post("/api/v1/setup/verify", &attempt(given)).await;
            assert_eq!(reply.status, StatusCode::CONFLICT);
        }
    }

    let locked = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    for _ in 0..5 {
        locked.post("/api/v1/setup/verify", &attempt("nope")).await;
    }
    locked
        .store
        .lock()
        .users
        .push(user("ada@x.io", "right", false));
    let reply = locked
        .post("/api/v1/setup/verify", &attempt("s3cret"))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn setup_locks_after_repeated_wrong_passwords() {
    let app = TestApp::with(Options {
        first_password: Some("s3cret".into()),
        ..Options::default()
    });
    let attempt = |setup: &str| {
        json!({"name":"Ada","email":"ada@x.io","password":"pw123456","setup_password":setup})
            .to_string()
    };
    for _ in 0..5 {
        let wrong = app.post("/api/v1/setup", &attempt("nope")).await;
        assert_eq!(wrong.status, StatusCode::FORBIDDEN);
    }
    let locked = app.post("/api/v1/setup", &attempt("s3cret")).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        locked.error(),
        "too many failed setup attempts \u{2014} try again later"
    );
    assert!(locked.headers.contains_key("retry-after"));
    assert!(app.store.lock().users.is_empty());
}

#[tokio::test]
async fn setup_is_unavailable_without_the_first_password() {
    for first_password in [None, Some(String::new())] {
        let app = TestApp::with(Options {
            first_password,
            ..Options::default()
        });
        let reply = app.post("/api/v1/setup", "{}").await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            reply.error(),
            "FORGEBOX_FIRST_PASSWORD not set \u{2014} cannot bootstrap"
        );
    }
}

#[tokio::test]
async fn login_matrix() {
    let app = TestApp::new();
    app.store
        .lock()
        .users
        .push(user("ada@x.io", "right", false));
    app.store.lock().users.push(UserRecord {
        email: "off@x.io".into(),
        ..user("off@x.io", "right", true)
    });

    let cases = [
        (
            "{bad",
            StatusCode::BAD_REQUEST,
            "invalid request body: key must be a string at line 1 column 2",
        ),
        (
            r#"{"email":"a"}"#,
            StatusCode::BAD_REQUEST,
            "email and password are required",
        ),
        (
            r#"{"email":"ghost@x.io","password":"x"}"#,
            StatusCode::UNAUTHORIZED,
            "invalid email or password",
        ),
        (
            r#"{"email":"ada@x.io","password":"wrong"}"#,
            StatusCode::UNAUTHORIZED,
            "invalid email or password",
        ),
        (
            r#"{"email":"off@x.io","password":"right"}"#,
            StatusCode::FORBIDDEN,
            "account is disabled",
        ),
    ];
    for (body, status, want) in cases {
        let reply = app.post("/api/v1/auth/login", body).await;
        assert_eq!(reply.status, status, "{body}");
        assert_eq!(reply.error(), want, "{body}");
    }

    let ok = app
        .post(
            "/api/v1/auth/login",
            r#"{"email":"ada@x.io","password":"right"}"#,
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK);
    let body = ok.json();
    assert_eq!(body["token"].as_str().unwrap().len(), 64);
    assert_eq!(
        body["user"],
        json!({"id":"u1","name":"Ada","email":"ada@x.io","role":"admin"})
    );
    let text = ok.text();
    assert!(text.starts_with("{\"token\":"), "{text}");
    assert!(
        text.contains(r#""user":{"email":"ada@x.io","id":"u1","name":"Ada","role":"admin"}"#),
        "{text}"
    );
}

#[tokio::test]
async fn dashboard_is_served_under_root_with_spa_fallback() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("_app/immutable")).unwrap();
    std::fs::write(dir.path().join("index.html"), "<html>shell</html>").unwrap();
    std::fs::write(dir.path().join("_app/immutable/app.js"), "console.log(1)").unwrap();
    std::fs::write(dir.path().join("favicon.png"), [0x89, b'P']).unwrap();
    std::fs::write(dir.path().join("favicon.svg"), "<svg/>").unwrap();
    let app = TestApp::with(Options {
        dashboard: crate::Dashboard::from_dir(dir.path()),
        ..Options::default()
    });

    let root = app.get("/").await;
    assert_eq!(root.status, StatusCode::OK);
    assert_eq!(root.text(), "<html>shell</html>");
    assert_eq!(root.headers[header::CONTENT_TYPE], "text/html");
    assert_eq!(root.headers[header::CACHE_CONTROL], "no-cache");

    let page = app.get("/dashboard/agents/1").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.text(), "<html>shell</html>");

    let js = app.get("/_app/immutable/app.js").await;
    assert_eq!(js.status, StatusCode::OK);
    assert!(
        js.headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .contains("javascript")
    );
    assert_eq!(
        js.headers[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        app.get("/favicon.png").await.headers[header::CONTENT_TYPE],
        "image/png"
    );
    assert_eq!(
        app.get("/favicon.svg").await.headers[header::CONTENT_TYPE],
        "image/svg+xml"
    );

    assert_eq!(app.get("/missing.js").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        app.get("/api/v1/unknown").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get("/healthz").await.text(), "ok");
    assert_eq!(
        app.get("/%2e%2e/etc/passwd").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.post("/dashboard", "{}").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn dashboard_requires_an_index() {
    let dir = tempfile::tempdir().unwrap();
    assert!(crate::Dashboard::from_dir(dir.path()).is_none());
}
