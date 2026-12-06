use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use fb_config::Config;
use fb_crypto::SecretBox;
use fb_sdk::{
    ChannelPlugin, PluginMeta, PluginType, ProviderPlugin, ProviderRecord, ProviderStore,
    ToolPlugin,
};
use serde_json::error::Category;
use serde_json::{Map, Value};
use tracing::{error, info, warn};

use crate::Error;
use crate::factory::new_provider;
use crate::tools::builtin_tool_plugins;

struct ProviderEntry {
    plugin: Arc<dyn ProviderPlugin>,
    id: String,
    record_type: String,
}

#[derive(Default)]
struct State {
    providers: BTreeMap<String, ProviderEntry>,
    channels: BTreeMap<String, Arc<dyn ChannelPlugin>>,
    tools: BTreeMap<String, Arc<dyn ToolPlugin>>,
}

#[derive(Default)]
pub struct Registry {
    state: RwLock<State>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn load_builtins(&self, cfg: &Config) -> Result<(), Error> {
        for (name, settings) in &cfg.providers {
            info!(name = %name, "loading provider plugin");
            let provider = match new_provider(name) {
                Ok(p) => p,
                Err(e) => {
                    warn!(name = %name, error = %e, "skipping provider");
                    continue;
                }
            };
            let config: Map<String, Value> = settings
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            provider
                .init(config)
                .await
                .map_err(|source| Error::InitProvider {
                    name: name.clone(),
                    source,
                })?;
            self.register_provider(provider);
        }

        for tool in builtin_tool_plugins() {
            self.register_tool(tool);
        }
        Ok(())
    }

    pub async fn load_from_store(
        &self,
        store: &dyn ProviderStore,
        sb: &SecretBox,
    ) -> Result<(), Error> {
        let rows = store.list_providers().await.map_err(Error::ListProviders)?;
        for row in &rows {
            if let Err(e) = self.register_stored_provider(row, sb).await {
                error!(
                    id = %row.id,
                    name = %row.name,
                    provider_type = %row.provider_type,
                    error = %e,
                    "stored provider not registered"
                );
            }
        }
        Ok(())
    }

    pub async fn add_stored_provider(
        &self,
        row: &ProviderRecord,
        sb: &SecretBox,
    ) -> Result<(), Error> {
        self.register_stored_provider(row, sb).await
    }

    async fn register_stored_provider(
        &self,
        row: &ProviderRecord,
        sb: &SecretBox,
    ) -> Result<(), Error> {
        if self.read().providers.contains_key(&row.name) {
            return Err(Error::AlreadyRegistered {
                name: row.name.clone(),
            });
        }

        let plain = sb
            .decrypt(&row.config_encrypted)
            .map_err(Error::DecryptConfig)?;
        let config = serde_json::from_slice::<Option<Map<String, Value>>>(&plain)
            .map_err(|err| Error::ParseConfig {
                reason: unreadable_config(&err),
            })?
            .unwrap_or_default();
        let provider = new_provider(&row.provider_type)?;
        provider.init(config).await.map_err(Error::Init)?;

        self.write().providers.insert(
            row.name.clone(),
            ProviderEntry {
                plugin: provider,
                id: row.id.clone(),
                record_type: row.provider_type.clone(),
            },
        );
        Ok(())
    }

    pub fn register_provider(&self, p: Arc<dyn ProviderPlugin>) {
        let name = p.name().to_owned();
        self.write().providers.insert(
            name.clone(),
            ProviderEntry {
                plugin: p,
                id: String::new(),
                record_type: name,
            },
        );
    }

    pub async fn unregister_provider_by_id(&self, id: &str) -> bool {
        let removed = {
            let mut state = self.write();
            let key = state
                .providers
                .iter()
                .find(|(_, e)| !e.id.is_empty() && e.id == id)
                .map(|(name, _)| name.clone());
            key.and_then(|k| state.providers.remove(&k))
        };
        let Some(entry) = removed else {
            return false;
        };
        if let Err(e) = entry.plugin.shutdown().await {
            warn!(id = %id, error = %e, "provider shutdown failed during unregister");
        }
        true
    }

    pub fn register_channel(&self, c: Arc<dyn ChannelPlugin>) {
        let name = c.name().to_owned();
        self.write().channels.insert(name, c);
    }

    pub fn register_tool(&self, t: Arc<dyn ToolPlugin>) {
        let name = t.name().to_owned();
        self.write().tools.insert(name, t);
    }

    pub fn get_provider(&self, name: &str) -> Result<Arc<dyn ProviderPlugin>, Error> {
        self.read()
            .providers
            .get(name)
            .map(|e| Arc::clone(&e.plugin))
            .ok_or_else(|| Error::ProviderNotFound {
                name: name.to_owned(),
            })
    }

    pub fn list_providers(&self) -> Vec<PluginMeta> {
        self.read()
            .providers
            .iter()
            .map(|(name, e)| PluginMeta {
                name: name.clone(),
                version: e.plugin.version().to_owned(),
                plugin_type: PluginType::Provider,
                builtin: e.id.is_empty(),
                id: e.id.clone(),
                provider_type: e.record_type.clone(),
                models: e.plugin.models(),
            })
            .collect()
    }

    pub fn list_tools(&self) -> Vec<Arc<dyn ToolPlugin>> {
        self.read().tools.values().cloned().collect()
    }

    pub fn list_channels(&self) -> Vec<PluginMeta> {
        self.read()
            .channels
            .values()
            .map(|c| PluginMeta {
                name: c.name().to_owned(),
                version: c.version().to_owned(),
                plugin_type: PluginType::Channel,
                builtin: true,
                ..Default::default()
            })
            .collect()
    }

    pub async fn shutdown(&self) {
        let (providers, channels) = {
            let state = self.read();
            let providers: Vec<_> = state
                .providers
                .iter()
                .map(|(n, e)| (n.clone(), Arc::clone(&e.plugin)))
                .collect();
            let channels: Vec<_> = state
                .channels
                .iter()
                .map(|(n, c)| (n.clone(), Arc::clone(c)))
                .collect();
            (providers, channels)
        };
        for (name, p) in providers {
            if let Err(e) = p.shutdown().await {
                error!(name = %name, error = %e, "provider shutdown error");
            }
        }
        for (name, c) in channels {
            if let Err(e) = c.shutdown().await {
                error!(name = %name, error = %e, "channel shutdown error");
            }
        }
    }
}

fn unreadable_config(err: &serde_json::Error) -> String {
    match err.classify() {
        Category::Data => "the decrypted config is not a JSON object".to_owned(),
        Category::Syntax => format!(
            "the decrypted config is not JSON (line {}, column {})",
            err.line(),
            err.column()
        ),
        Category::Eof => format!(
            "the decrypted config ends early (line {}, column {})",
            err.line(),
            err.column()
        ),
        Category::Io => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;
    use fb_sdk::{
        ChannelPlugin, CompletionRequest, CompletionResponse, MessageHandler, Model,
        OutboundMessage, Plugin, StreamResponse,
    };

    use super::*;
    use crate::factory::label_for_type;
    use crate::tools::{BuiltinTool, builtin_tools};

    #[derive(Default)]
    struct MockProvider {
        name: String,
        shutdown_done: AtomicBool,
        fail_shutdown: bool,
        inits: Mutex<Vec<Map<String, Value>>>,
    }

    impl MockProvider {
        fn named(name: &str) -> Arc<Self> {
            Arc::new(Self {
                name: name.into(),
                ..Default::default()
            })
        }
    }

    #[async_trait]
    impl Plugin for MockProvider {
        fn name(&self) -> &str {
            &self.name
        }
        fn version(&self) -> &str {
            "1.0.0"
        }
        async fn init(&self, config: Map<String, Value>) -> fb_sdk::Result<()> {
            self.inits.lock().unwrap().push(config);
            Ok(())
        }
        async fn shutdown(&self) -> fb_sdk::Result<()> {
            self.shutdown_done.store(true, Ordering::SeqCst);
            if self.fail_shutdown {
                return Err(fb_sdk::Error::Config("boom".into()));
            }
            Ok(())
        }
    }

    #[async_trait]
    impl ProviderPlugin for MockProvider {
        fn models(&self) -> Vec<Model> {
            Vec::new()
        }
        async fn stream(&self, _req: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
            Err(fb_sdk::Error::Config("unused".into()))
        }
        async fn complete(&self, _req: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
            Err(fb_sdk::Error::Config("unused".into()))
        }
    }

    struct MockChannel {
        name: String,
        shutdown_done: AtomicBool,
    }

    impl MockChannel {
        fn named(name: &str) -> Arc<Self> {
            Arc::new(Self {
                name: name.into(),
                shutdown_done: AtomicBool::new(false),
            })
        }
    }

    #[async_trait]
    impl Plugin for MockChannel {
        fn name(&self) -> &str {
            &self.name
        }
        fn version(&self) -> &str {
            "1.0.0"
        }
        async fn init(&self, _config: Map<String, Value>) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn shutdown(&self) -> fb_sdk::Result<()> {
            self.shutdown_done.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[async_trait]
    impl ChannelPlugin for MockChannel {
        async fn listen(&self, _handler: MessageHandler) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn send(&self, _msg: &OutboundMessage) -> fb_sdk::Result<()> {
            Ok(())
        }
    }

    struct FakeStore {
        rows: Vec<ProviderRecord>,
        fail: bool,
    }

    #[async_trait]
    impl ProviderStore for FakeStore {
        async fn create_provider(&self, _p: &ProviderRecord) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn get_provider(&self, id: &str) -> fb_sdk::Result<ProviderRecord> {
            Err(fb_sdk::Error::NotFound(id.into()))
        }
        async fn update_provider(&self, _p: &ProviderRecord) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn delete_provider(&self, _id: &str) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn list_providers(&self) -> fb_sdk::Result<Vec<ProviderRecord>> {
            if self.fail {
                return Err(fb_sdk::Error::Config("db down".into()));
            }
            Ok(self.rows.clone())
        }
    }

    fn secret_box() -> SecretBox {
        SecretBox::new(&[7u8; 32]).unwrap()
    }

    fn row(sb: &SecretBox, id: &str, name: &str, typ: &str, cfg: &str) -> ProviderRecord {
        ProviderRecord {
            id: id.into(),
            provider_type: typ.into(),
            name: name.into(),
            config_encrypted: sb.encrypt(cfg.as_bytes()).unwrap(),
            ..Default::default()
        }
    }

    fn insert_stored(r: &Registry, key: &str, p: Arc<MockProvider>, id: &str, typ: &str) {
        r.write().providers.insert(
            key.into(),
            ProviderEntry {
                plugin: p,
                id: id.into(),
                record_type: typ.into(),
            },
        );
    }

    type LoggedEvent = (tracing::Level, BTreeMap<String, String>);

    #[derive(Clone, Default)]
    struct Logs(Arc<Mutex<Vec<LoggedEvent>>>);

    impl Logs {
        fn at(&self, level: tracing::Level) -> Vec<BTreeMap<String, String>> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .filter(|(l, _)| *l == level)
                .map(|(_, fields)| fields.clone())
                .collect()
        }
    }

    struct Fields(BTreeMap<String, String>);

    impl tracing::field::Visit for Fields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.insert(field.name().to_owned(), format!("{value:?}"));
        }
    }

    impl tracing::Subscriber for Logs {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = Fields(BTreeMap::new());
            event.record(&mut fields);
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), fields.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[test]
    fn new_registry_is_empty() {
        let r = Registry::new();
        assert!(r.list_providers().is_empty());
        assert!(r.list_tools().is_empty());
        assert!(r.list_channels().is_empty());
    }

    #[test]
    fn register_and_get_provider() {
        let r = Registry::new();
        r.register_provider(MockProvider::named("my-provider"));
        let got = r.get_provider("my-provider").unwrap();
        assert_eq!(got.name(), "my-provider");
    }

    #[test]
    fn get_provider_not_found() {
        let r = Registry::new();
        let err = r.get_provider("nonexistent").err().unwrap();
        assert!(err.to_string().contains("nonexistent"));
        assert_eq!(err.to_string(), "provider \"nonexistent\" not found");
    }

    #[test]
    fn list_providers_returns_all_sorted() {
        let r = Registry::new();
        r.register_provider(MockProvider::named("prov-b"));
        r.register_provider(MockProvider::named("prov-a"));
        let names: Vec<_> = r.list_providers().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["prov-a", "prov-b"]);
    }

    #[test]
    fn list_providers_builtins_have_empty_id() {
        let r = Registry::new();
        r.register_provider(MockProvider::named("builtin"));
        let metas = r.list_providers();
        assert_eq!(metas.len(), 1);
        assert!(metas[0].builtin);
        assert!(metas[0].id.is_empty());
        assert_eq!(metas[0].provider_type, "builtin");
        assert_eq!(metas[0].plugin_type, PluginType::Provider);
    }

    #[test]
    fn register_provider_twice_replaces() {
        let r = Registry::new();
        let first = MockProvider::named("dup");
        r.register_provider(first.clone());
        r.register_provider(MockProvider::named("dup"));
        assert_eq!(r.list_providers().len(), 1);
        assert!(!first.shutdown_done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn unregister_removes_provider() {
        let r = Registry::new();
        let p = MockProvider::named("stored");
        insert_stored(&r, "stored", p.clone(), "db-row-1", "anthropic-api");

        assert!(r.unregister_provider_by_id("db-row-1").await);
        assert!(p.shutdown_done.load(Ordering::SeqCst));
        assert!(r.get_provider("stored").is_err());
    }

    #[tokio::test]
    async fn unregister_still_removes_when_shutdown_fails() {
        let r = Registry::new();
        let p = Arc::new(MockProvider {
            name: "stored".into(),
            fail_shutdown: true,
            ..Default::default()
        });
        insert_stored(&r, "stored", p.clone(), "db-row-1", "anthropic-api");

        assert!(r.unregister_provider_by_id("db-row-1").await);
        assert!(r.get_provider("stored").is_err());
    }

    #[tokio::test]
    async fn unregister_skips_builtins() {
        let r = Registry::new();
        r.register_provider(MockProvider::named("builtin"));
        assert!(!r.unregister_provider_by_id("").await);
        assert!(r.get_provider("builtin").is_ok());
    }

    #[tokio::test]
    async fn unregister_false_for_missing_id() {
        let r = Registry::new();
        assert!(!r.unregister_provider_by_id("unknown-id").await);
    }

    #[test]
    fn register_channel_and_list() {
        let r = Registry::new();
        r.register_channel(MockChannel::named("slack"));
        let channels = r.list_channels();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "slack");
        assert_eq!(channels[0].plugin_type, PluginType::Channel);
        assert!(channels[0].builtin);
    }

    #[test]
    fn register_tool_and_list() {
        let r = Registry::new();
        r.register_tool(Arc::new(BuiltinTool {
            name: "glob".into(),
            desc: "find files".into(),
            schema: Map::new(),
            destructive: false,
        }));
        r.register_tool(Arc::new(BuiltinTool {
            name: "bash".into(),
            desc: "run commands".into(),
            schema: Map::new(),
            destructive: false,
        }));
        let names: Vec<_> = r.list_tools().iter().map(|t| t.name().to_owned()).collect();
        assert_eq!(names, ["bash", "glob"]);
    }

    #[test]
    fn new_provider_known_types() {
        for typ in ["anthropic-api", "openai", "ollama"] {
            let p = new_provider(typ).unwrap();
            assert_eq!(p.name(), typ);
            assert!(label_for_type(typ).is_some());
        }
    }

    #[test]
    fn new_provider_unknown_type() {
        for typ in ["not-a-real-provider", "anthropic", "anthropic-subscription"] {
            let err = new_provider(typ).err().unwrap();
            assert_eq!(
                err.to_string(),
                format!("unknown built-in provider \"{typ}\"")
            );
        }
    }

    #[test]
    fn labels() {
        let cases = [
            ("anthropic-api", Some("Anthropic (API)")),
            ("anthropic", None),
            ("anthropic-subscription", None),
            ("openai", Some("OpenAI")),
            ("ollama", Some("Ollama")),
            ("nope", None),
        ];
        for (typ, want) in cases {
            assert_eq!(label_for_type(typ), want, "{typ}");
        }
    }

    #[tokio::test]
    async fn builtin_tool_execute_reports_host_delegation_error() {
        let bt = BuiltinTool {
            name: "bash".into(),
            desc: "run commands".into(),
            schema: Map::new(),
            destructive: false,
        };
        let res = bt.execute(&serde_json::json!({})).await.unwrap();
        assert!(res.is_error);
        assert_eq!(
            res.content,
            "tool execution must be routed through VM orchestrator"
        );
    }

    #[test]
    fn builtin_tool_read_only() {
        let cases = [
            ("file_read", true),
            ("glob", true),
            ("grep", true),
            ("bash", false),
            ("file_write", false),
        ];
        for (name, want) in cases {
            let bt = BuiltinTool {
                name: name.into(),
                desc: String::new(),
                schema: Map::new(),
                destructive: false,
            };
            assert_eq!(bt.is_read_only(&Value::Null), want, "{name}");
        }
    }

    #[test]
    fn builtin_tool_names_and_destructive_flags_are_pinned() {
        let got: Vec<(String, bool)> = builtin_tools()
            .into_iter()
            .map(|t| (t.name, t.destructive))
            .collect();
        let want = [
            ("bash", false),
            ("file_read", false),
            ("file_write", false),
            ("file_edit", false),
            ("glob", false),
            ("grep", false),
            ("web_fetch", false),
            ("list_agents", false),
            ("get_agent", false),
            ("create_agent", false),
            ("update_agent", true),
            ("delete_agent", true),
            ("list_providers", false),
            ("list_models_for_provider", false),
        ];
        let want: Vec<(String, bool)> = want.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn builtin_tool_schemas_are_objects() {
        for t in builtin_tools() {
            assert_eq!(
                t.schema.get("type"),
                Some(&Value::from("object")),
                "{}",
                t.name
            );
            assert!(
                t.schema.get("properties").is_some_and(Value::is_object),
                "{}",
                t.name
            );
            if let Some(req) = t.schema.get("required") {
                let props = t.schema["properties"].as_object().unwrap();
                for r in req.as_array().unwrap() {
                    assert!(props.contains_key(r.as_str().unwrap()), "{}", t.name);
                }
            }
        }
    }

    #[test]
    fn builtin_schema_shapes() {
        let tools = builtin_tools();
        let find = |n: &str| tools.iter().find(|t| t.name == n).unwrap();
        assert!(find("list_agents").schema.get("required").is_none());
        assert!(find("list_providers").schema.get("required").is_none());
        assert_eq!(
            find("create_agent").schema["properties"]["sharing"]["default"],
            "personal"
        );
    }

    #[tokio::test]
    async fn load_builtins_registers_tools_and_skips_unknown_providers() {
        let r = Registry::new();
        let mut cfg = Config::default();
        cfg.providers.insert("google".into(), Default::default());
        cfg.providers.insert("ollama".into(), Default::default());
        r.load_builtins(&cfg).await.unwrap();

        let names: Vec<_> = r.list_providers().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["ollama"]);
        assert_eq!(r.list_tools().len(), 14);
    }

    #[tokio::test]
    async fn load_builtins_init_failure_aborts() {
        let r = Registry::new();
        let mut cfg = Config::default();
        cfg.providers.insert("openai".into(), Default::default());
        let err = r.load_builtins(&cfg).await.unwrap_err();
        assert!(
            err.to_string().starts_with("init provider openai: "),
            "{err}"
        );
        assert!(r.list_tools().is_empty());
    }

    #[tokio::test]
    async fn add_stored_provider_sets_metadata_and_passes_whole_config() {
        let sb = secret_box();
        let r = Registry::new();
        let rec = row(
            &sb,
            "id-1",
            "My Ollama",
            "ollama",
            r#"{"base_url":"http://x:1"}"#,
        );
        r.add_stored_provider(&rec, &sb).await.unwrap();

        let metas = r.list_providers();
        assert_eq!(metas.len(), 1);
        assert_eq!(metas[0].name, "My Ollama");
        assert_eq!(metas[0].id, "id-1");
        assert_eq!(metas[0].provider_type, "ollama");
        assert!(!metas[0].builtin);
        assert!(r.get_provider("My Ollama").is_ok());
    }

    #[tokio::test]
    async fn add_stored_provider_errors() {
        let sb = secret_box();
        let other = SecretBox::new(&[9u8; 32]).unwrap();
        let r = Registry::new();
        r.register_provider(MockProvider::named("taken"));

        let cases = [
            (
                row(&sb, "1", "taken", "ollama", "{}"),
                "name \"taken\" already registered",
            ),
            (
                ProviderRecord {
                    config_encrypted: other.encrypt(b"{}").unwrap(),
                    ..row(&sb, "2", "a", "ollama", "{}")
                },
                "decrypt config: ",
            ),
            (row(&sb, "3", "b", "ollama", "[1]"), "parse config: "),
            (
                row(&sb, "4", "c", "mystery", "{}"),
                "unknown built-in provider \"mystery\"",
            ),
            (row(&sb, "5", "d", "openai", "{}"), "init: "),
        ];
        for (rec, want) in cases {
            let err = r.add_stored_provider(&rec, &sb).await.unwrap_err();
            assert!(err.to_string().starts_with(want), "{err} vs {want}");
        }
        assert_eq!(r.list_providers().len(), 1);
    }

    #[tokio::test]
    async fn a_config_that_cannot_be_parsed_says_why_and_never_shows_its_content() {
        let sb = secret_box();
        let r = Registry::new();
        let cases = [
            (
                r#""sk-secret""#,
                "parse config: the decrypted config is not a JSON object",
            ),
            (
                r#"{"api_key": "sk-secret""#,
                "parse config: the decrypted config ends early (line 1, column 23)",
            ),
            (
                "sk-secret",
                "parse config: the decrypted config is not JSON (line 1, column 1)",
            ),
        ];
        for (config, want) in cases {
            let err = r
                .add_stored_provider(&row(&sb, "1", "O", "ollama", config), &sb)
                .await
                .unwrap_err();
            assert_eq!(err.to_string(), want, "{config}");
            assert!(!format!("{err:?}").contains("sk-secret"), "{err:?}");
        }
    }

    #[tokio::test]
    async fn stored_null_config_is_empty_map() {
        let sb = secret_box();
        let r = Registry::new();
        let rec = row(&sb, "1", "O", "ollama", "null");
        r.add_stored_provider(&rec, &sb).await.unwrap();
        assert_eq!(r.list_providers().len(), 1);
    }

    #[tokio::test]
    async fn load_from_store_skips_bad_rows() {
        let sb = secret_box();
        let store = FakeStore {
            rows: vec![
                row(&sb, "1", "Good", "ollama", "{}"),
                row(&sb, "2", "Bad type", "mystery", "{}"),
                row(&sb, "3", "Good", "ollama", "{}"),
                ProviderRecord {
                    config_encrypted: "garbage".into(),
                    ..row(&sb, "4", "Corrupt", "ollama", "{}")
                },
            ],
            fail: false,
        };
        let r = Registry::new();
        r.load_from_store(&store, &sb).await.unwrap();
        let metas = r.list_providers();
        assert_eq!(metas.len(), 1);
        assert_eq!(metas[0].id, "1");
    }

    #[tokio::test]
    async fn load_from_store_logs_an_error_naming_each_row_it_cannot_register() {
        let sb = secret_box();
        let store = FakeStore {
            rows: vec![
                row(
                    &sb,
                    "row-7",
                    "Anthropic (Subscription)",
                    "anthropic-subscription",
                    "{}",
                ),
                row(&sb, "row-8", "Ollama", "ollama", "{}"),
            ],
            fail: false,
        };
        let logs = Logs::default();
        let r = Registry::new();
        {
            let _guard = tracing::subscriber::set_default(logs.clone());
            r.load_from_store(&store, &sb).await.unwrap();
        }

        let errors = logs.at(tracing::Level::ERROR);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["id"], "row-7");
        assert_eq!(errors[0]["name"], "Anthropic (Subscription)");
        assert_eq!(errors[0]["provider_type"], "anthropic-subscription");
        assert_eq!(
            errors[0]["error"],
            "unknown built-in provider \"anthropic-subscription\""
        );
        assert_eq!(errors[0]["message"], "stored provider not registered");
        let ids: Vec<_> = r.list_providers().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["row-8"]);
    }

    #[tokio::test]
    async fn load_from_store_list_error() {
        let sb = secret_box();
        let store = FakeStore {
            rows: Vec::new(),
            fail: true,
        };
        let err = Registry::new()
            .load_from_store(&store, &sb)
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("list providers: "));
    }

    #[tokio::test]
    async fn shutdown_stops_providers_and_channels_despite_errors() {
        let r = Registry::new();
        let bad = Arc::new(MockProvider {
            name: "a".into(),
            fail_shutdown: true,
            ..Default::default()
        });
        let good = MockProvider::named("b");
        let ch = MockChannel::named("slack");
        r.register_provider(bad.clone());
        r.register_provider(good.clone());
        r.register_channel(ch.clone());

        r.shutdown().await;
        assert!(bad.shutdown_done.load(Ordering::SeqCst));
        assert!(good.shutdown_done.load(Ordering::SeqCst));
        assert!(ch.shutdown_done.load(Ordering::SeqCst));
    }
}
