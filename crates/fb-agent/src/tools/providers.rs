use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::agent_crud::{ApiClient, ApiConfig, passthrough, simple_call};
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

type Providers = Option<Vec<Option<Map<String, Value>>>>;

#[derive(Debug, Default, Clone)]
pub struct ListProvidersTool {
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for ListProvidersTool {
    fn name(&self) -> &str {
        "list_providers"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        _input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let response = simple_call!(self.config, ctx, Method::GET, "/api/v1/providers", None);
        if response.status >= 400 {
            return Ok(passthrough(response));
        }
        let Ok(providers) = serde_json::from_str::<Providers>(&response.body) else {
            return Ok(ToolResult::ok(response.body));
        };
        let out: Vec<Value> = providers
            .unwrap_or_default()
            .iter()
            .map(|p| {
                let field = |key: &str| p.as_ref().and_then(|p| p.get(key)).cloned();
                serde_json::json!({
                    "name": field("name"),
                    "provider_type": field("provider_type"),
                    "builtin": field("builtin"),
                })
            })
            .collect();
        Ok(ToolResult::ok(Value::Array(out).to_string()))
    }
}

#[derive(Debug, Default, Clone)]
pub struct ListModelsForProviderTool {
    pub config: Option<ApiConfig>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ModelsArgs {
    provider: String,
}

#[async_trait]
impl Tool for ListModelsForProviderTool {
    fn name(&self) -> &str {
        "list_models_for_provider"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let provider = match parse_input::<ModelsArgs>(input) {
            Ok(args) if !args.provider.is_empty() => args.provider,
            Ok(_) => return Ok(ToolResult::error("missing required field: provider")),
            Err(err) => return Ok(ToolResult::error(err.to_string())),
        };
        let response = simple_call!(self.config, ctx, Method::GET, "/api/v1/providers", None);
        if response.status >= 400 {
            return Ok(passthrough(response));
        }
        let providers = match serde_json::from_str::<Providers>(&response.body) {
            Ok(providers) => providers,
            Err(err) => {
                return Ok(ToolResult::error(format!(
                    "could not parse providers response (HTTP {}): {err}",
                    response.status
                )));
            }
        };
        for p in providers.unwrap_or_default().into_iter().flatten() {
            if p.get("name").and_then(Value::as_str) == Some(provider.as_str()) {
                let models = p.get("models").cloned().unwrap_or(Value::Null);
                return Ok(ToolResult::ok(models.to_string()));
            }
        }
        Ok(ToolResult::error(format!("provider not found: {provider}")))
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn config(server: &MockServer) -> Option<ApiConfig> {
        Some(ApiConfig {
            url: server.uri(),
            token: "fbtask_test".to_string(),
        })
    }

    async fn serve(status: u16, body: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/providers"))
            .and(header("authorization", "Bearer fbtask_test"))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&server)
            .await;
        server
    }

    #[test]
    fn names() {
        assert_eq!(ListProvidersTool::default().name(), "list_providers");
        assert_eq!(
            ListModelsForProviderTool::default().name(),
            "list_models_for_provider"
        );
    }

    #[tokio::test]
    async fn list_providers_hides_models() {
        let server = serve(
            200,
            r#"[{"name":"Anthropic (API)","provider_type":"anthropic-api","builtin":false,"models":[{"id":"claude-opus-4","display_name":"Claude Opus 4"}]}]"#,
        )
        .await;
        let tool = ListProvidersTool {
            config: config(&server),
        };
        let res = tool
            .execute(&CancellationToken::new(), b"{}")
            .await
            .expect("execute");
        assert!(!res.is_error);
        assert_eq!(
            res.content,
            r#"[{"builtin":false,"name":"Anthropic (API)","provider_type":"anthropic-api"}]"#
        );
        assert!(!res.content.contains("claude-opus-4"));
    }

    #[tokio::test]
    async fn list_providers_gateway_error() {
        let server = serve(401, r#"{"error":"invalid token"}"#).await;
        let tool = ListProvidersTool {
            config: config(&server),
        };
        let res = tool
            .execute(&CancellationToken::new(), b"{}")
            .await
            .expect("execute");
        assert!(res.is_error);
        assert!(res.content.contains("invalid token"));
    }

    #[tokio::test]
    async fn list_providers_unparseable_body_returned_raw() {
        let server = serve(200, "not json").await;
        let tool = ListProvidersTool {
            config: config(&server),
        };
        let res = tool
            .execute(&CancellationToken::new(), b"{}")
            .await
            .expect("execute");
        assert!(!res.is_error);
        assert_eq!(res.content, "not json");
    }

    #[tokio::test]
    async fn list_providers_missing_config_is_error() {
        let tool = ListProvidersTool {
            config: Some(ApiConfig::default()),
        };
        let res = tool
            .execute(&CancellationToken::new(), b"{}")
            .await
            .expect("execute");
        assert!(res.is_error);
        assert_eq!(
            res.content,
            "FORGEBOX_API_URL and FORGEBOX_API_TOKEN must be set"
        );
    }

    #[tokio::test]
    async fn list_models_cases() {
        let body = r#"[
            {"name":"OpenAI","provider_type":"openai","builtin":false,"models":[{"id":"gpt-4.1","display_name":"GPT-4.1"}]},
            {"name":"Anthropic (API)","provider_type":"anthropic-api","builtin":false,"models":[{"id":"claude-opus-4","display_name":"Claude Opus 4"}]},
            {"name":"NoModels","provider_type":"x","builtin":true}
        ]"#;
        let server = serve(200, body).await;
        let tool = ListModelsForProviderTool {
            config: config(&server),
        };
        let cases = [
            (
                "OpenAI",
                false,
                r#"[{"display_name":"GPT-4.1","id":"gpt-4.1"}]"#,
            ),
            ("NoModels", false, "null"),
            ("Unknown", true, "provider not found: Unknown"),
        ];
        for (provider, is_error, want) in cases {
            let input = serde_json::json!({"provider": provider}).to_string();
            let res = tool
                .execute(&CancellationToken::new(), input.as_bytes())
                .await
                .expect("execute");
            assert_eq!(res.is_error, is_error, "{provider}");
            assert_eq!(res.content, want, "{provider}");
        }
    }

    #[rstest::rstest]
    #[case::missing("{}", "missing required field: provider")]
    #[case::empty(r#"{"provider":""}"#, "missing required field: provider")]
    #[case::not_a_string(
        r#"{"provider":7}"#,
        "invalid input: invalid type: integer `7`, expected a string"
    )]
    #[case::not_json("{bad", "invalid input: key must be a string")]
    #[tokio::test]
    async fn list_models_says_what_is_wrong_with_the_provider(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let res = ListModelsForProviderTool::default()
            .execute(&CancellationToken::new(), input.as_bytes())
            .await
            .expect("execute");
        assert!(res.is_error, "{input}");
        assert!(
            res.content.starts_with(expected),
            "{input}: {}",
            res.content
        );
    }

    #[tokio::test]
    async fn list_models_names_why_the_providers_response_is_unreadable() {
        let server = serve(200, "not json").await;
        let tool = ListModelsForProviderTool {
            config: config(&server),
        };
        let res = tool
            .execute(&CancellationToken::new(), br#"{"provider":"OpenAI"}"#)
            .await
            .expect("execute");
        assert!(res.is_error);
        assert!(
            res.content
                .starts_with("could not parse providers response (HTTP 200): expected ident"),
            "{}",
            res.content
        );
    }

    #[tokio::test]
    async fn list_models_missing_provider() {
        let tool = ListModelsForProviderTool::default();
        let res = tool
            .execute(&CancellationToken::new(), b"{}")
            .await
            .expect("execute");
        assert!(res.is_error);
        assert!(res.content.contains("provider"));
    }
}
