use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Meter {
    pub turns: i64,
    pub tool_calls: i64,
    pub input_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub output_tokens: i64,
    pub context_tokens: i64,
    pub context_window: i64,
    pub cost_usd: Option<f64>,
    pub quota: Option<Quota>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Quota {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used: f64,
    pub spent: f64,
    pub resets_at: i64,
}

impl Window {
    fn after(before: Option<Self>, report: &Value) -> Option<Self> {
        let Some(level) = report["utilization"].as_f64() else {
            return before;
        };
        let resets_at = report["resetsAt"].as_i64().unwrap_or(0);
        Some(match before {
            None => Self {
                used: level,
                spent: 0.0,
                resets_at,
            },
            Some(before) if before.resets_at != resets_at => Self {
                used: level,
                spent: before.spent + level,
                resets_at,
            },
            Some(before) => Self {
                used: before.used.max(level),
                spent: before.spent + (level - before.used).max(0.0),
                resets_at,
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    pub input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Thought(String),
    Action(String),
    Result(String),
    Message(String),
    Spent { response: String, tokens: Tokens },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Answered(String),
    Failed(String),
}

#[derive(Debug, Default)]
pub struct Transcript {
    pub model: String,
    pub activity: String,
    pub verdict: Option<Verdict>,
    pub response: String,
    streaming: HashMap<String, String>,
    responses: HashMap<String, [i64; 4]>,
    tool_calls: i64,
    context_tokens: i64,
    totals: Option<[i64; 4]>,
    context_window: i64,
    cost_usd: Option<f64>,
    quota: Option<Quota>,
}

const INPUT: usize = 0;
const CACHE_READ: usize = 1;
const CACHE_WRITE: usize = 2;
const OUTPUT: usize = 3;

const USAGE_FIELDS: [&str; 4] = [
    "input_tokens",
    "cache_read_input_tokens",
    "cache_creation_input_tokens",
    "output_tokens",
];

const TOTAL_FIELDS: [&str; 4] = [
    "inputTokens",
    "cacheReadInputTokens",
    "cacheCreationInputTokens",
    "outputTokens",
];

const TARGETS: [&str; 7] = [
    "command",
    "file_path",
    "pattern",
    "url",
    "query",
    "description",
    "path",
];

#[must_use]
pub fn headless_command(model: &str) -> String {
    let mut command = "claude -p --output-format stream-json --verbose \
        --include-partial-messages --thinking-display summarized --dangerously-skip-permissions --strict-mcp-config"
        .to_owned();
    if !model.is_empty() {
        command.push_str(&format!(" --model '{}'", model.replace('\'', "'\\''")));
    }
    command
}

impl Transcript {
    pub fn read(&mut self, line: &str) -> Vec<Entry> {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        self.response.clear();
        match text_of(&event, "type") {
            "stream_event" => return self.partial(&event),
            "system" => self.system(&event),
            "assistant" => return self.response(&event),
            "user" => return results(&event),
            "result" => self.end(&event),
            "rate_limit_event" => self.limits(&event),
            _ => {}
        }
        Vec::new()
    }

    #[must_use]
    pub fn meter(&self) -> Meter {
        let summed = self.responses.values().fold([0; 4], |mut sum, usage| {
            for (total, one) in sum.iter_mut().zip(usage) {
                *total += one;
            }
            sum
        });
        let tokens = self.totals.unwrap_or(summed);
        Meter {
            turns: i64::try_from(self.responses.len()).unwrap_or(i64::MAX),
            tool_calls: self.tool_calls,
            input_tokens: tokens[INPUT],
            cache_read_tokens: tokens[CACHE_READ],
            cache_write_tokens: tokens[CACHE_WRITE],
            output_tokens: tokens[OUTPUT],
            context_tokens: self.context_tokens,
            context_window: self.context_window,
            cost_usd: self.cost_usd,
            quota: self.quota,
        }
    }

    fn limits(&mut self, event: &Value) {
        let windows = &event["rate_limit_info"]["unifiedWindows"];
        let before = self.quota.unwrap_or_default();
        let after = Quota {
            five_hour: Window::after(before.five_hour, &windows["five_hour"]),
            seven_day: Window::after(before.seven_day, &windows["seven_day"]),
        };
        if after != Quota::default() {
            self.quota = Some(after);
        }
    }

    fn system(&mut self, event: &Value) {
        match text_of(event, "subtype") {
            "init" => text_of(event, "model").clone_into(&mut self.model),
            "thinking_tokens" => "Thinking".clone_into(&mut self.activity),
            _ => {}
        }
    }

    fn response(&mut self, event: &Value) -> Vec<Entry> {
        let message = &event["message"];
        let usage = USAGE_FIELDS.map(|field| message["usage"][field].as_i64().unwrap_or(0));
        text_of(message, "id").clone_into(&mut self.response);
        self.responses.insert(self.response.clone(), usage);
        if event["parent_tool_use_id"].is_null() {
            self.context_tokens = usage[INPUT] + usage[CACHE_READ] + usage[CACHE_WRITE];
        }
        let mut entries = Vec::new();
        for block in message["content"].as_array().into_iter().flatten() {
            let (entry, activity) = match text_of(block, "type") {
                "thinking" => (
                    Entry::Thought(text_of(block, "thinking").to_owned()),
                    "Thinking".to_owned(),
                ),
                "text" => (
                    Entry::Message(text_of(block, "text").to_owned()),
                    "Writing".to_owned(),
                ),
                "tool_use" => {
                    self.tool_calls += 1;
                    let action = action_of(block);
                    (Entry::Action(action.clone()), action)
                }
                _ => continue,
            };
            self.activity = activity.lines().next().unwrap_or_default().to_owned();
            entries.push(entry);
        }
        entries
    }

    fn partial(&mut self, event: &Value) -> Vec<Entry> {
        let agent = text_of(event, "parent_tool_use_id").to_owned();
        let part = &event["event"];
        match text_of(part, "type") {
            "message_start" => {
                let id = text_of(&part["message"], "id").to_owned();
                self.streaming.insert(agent, id);
            }
            "message_delta" => {
                if let Some(response) = self.streaming.remove(&agent) {
                    let usage =
                        USAGE_FIELDS.map(|field| part["usage"][field].as_i64().unwrap_or(0));
                    self.responses.insert(response.clone(), usage);
                    let tokens = Tokens {
                        input: usage[INPUT],
                        cache_read: usage[CACHE_READ],
                        cache_write: usage[CACHE_WRITE],
                        output: usage[OUTPUT],
                    };
                    return vec![Entry::Spent { response, tokens }];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn end(&mut self, event: &Value) {
        self.cost_usd = event["total_cost_usd"].as_f64();
        if let Some(models) = event["modelUsage"].as_object() {
            let mut totals = [0; 4];
            for usage in models.values() {
                for (total, field) in totals.iter_mut().zip(TOTAL_FIELDS) {
                    *total += usage[field].as_i64().unwrap_or(0);
                }
            }
            self.totals = Some(totals);
            self.context_window = models
                .get(&self.model)
                .and_then(|usage| usage["contextWindow"].as_i64())
                .unwrap_or(0);
        }
        let answer = text_of(event, "result");
        let failed = event["is_error"].as_bool().unwrap_or(true);
        self.verdict = Some(if !failed {
            Verdict::Answered(answer.to_owned())
        } else if answer.is_empty() {
            Verdict::Failed(text_of(event, "subtype").to_owned())
        } else {
            Verdict::Failed(answer.to_owned())
        });
    }
}

fn text_of<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

fn action_of(block: &Value) -> String {
    let input = &block["input"];
    let target = TARGETS
        .iter()
        .find_map(|field| input[*field].as_str())
        .map_or_else(|| input.to_string(), str::to_owned);
    let target = match input["description"].as_str() {
        Some(purpose) if input["command"].is_string() && !purpose.trim().is_empty() => {
            format!("{}\n{target}", purpose.replace('\n', " "))
        }
        _ => target,
    };
    format!("{}: {target}", text_of(block, "name"))
}

fn results(event: &Value) -> Vec<Entry> {
    event["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| text_of(block, "type") == "tool_result")
        .map(|block| {
            let content = match &block["content"] {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .map(|part| text_of(part, "text"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            if block["is_error"].as_bool().unwrap_or(false) {
                Entry::Result(format!("Error: {content}"))
            } else {
                Entry::Result(content)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn assistant(id: &str, parent: Option<&str>, content: Value, output: i64) -> String {
        json!({"type": "assistant", "parent_tool_use_id": parent, "message": {
            "id": id, "content": [content],
            "usage": {"input_tokens": 2, "cache_creation_input_tokens": 100,
                      "cache_read_input_tokens": 1000, "output_tokens": output}}})
        .to_string()
    }

    fn tool(name: &str, input: Value) -> Value {
        json!({"type": "tool_use", "id": "t1", "name": name, "input": input})
    }

    #[test]
    fn the_model_is_named_at_the_start() {
        let mut t = Transcript::default();
        let entries = t.read(r#"{"type":"system","subtype":"init","model":"claude-sonnet-5-5"}"#);
        assert!(entries.is_empty());
        assert_eq!(t.model, "claude-sonnet-5-5");
    }

    #[rstest]
    #[case(json!({"type":"thinking","thinking":"Hmm"}), Entry::Thought("Hmm".into()), "Thinking")]
    #[case(json!({"type":"text","text":"Done"}), Entry::Message("Done".into()), "Writing")]
    #[case(tool("Bash", json!({"command":"cargo test"})), Entry::Action("Bash: cargo test".into()), "Bash: cargo test")]
    #[case(tool("Bash", json!({"command":"cargo test","description":"Run the tests"})), Entry::Action("Bash: Run the tests\ncargo test".into()), "Bash: Run the tests")]
    #[case(tool("Read", json!({"file_path":"/workspace/a"})), Entry::Action("Read: /workspace/a".into()), "Read: /workspace/a")]
    #[case(tool("Grep", json!({"pattern":"fn"})), Entry::Action("Grep: fn".into()), "Grep: fn")]
    #[case(tool("TodoWrite", json!({"todos":[]})), Entry::Action("TodoWrite: {\"todos\":[]}".into()), "TodoWrite: {\"todos\":[]}")]
    fn each_block_of_a_response_is_an_entry(
        #[case] block: Value,
        #[case] entry: Entry,
        #[case] activity: &str,
    ) {
        let mut t = Transcript::default();
        assert_eq!(t.read(&assistant("m1", None, block, 5)), [entry]);
        assert_eq!(t.activity, activity);
    }

    #[rstest]
    #[case(json!("ok"), false, "ok")]
    #[case(json!([{"type":"text","text":"a"},{"type":"text","text":"b"}]), false, "a\nb")]
    #[case(json!("boom"), true, "Error: boom")]
    fn a_tool_result_is_kept(#[case] content: Value, #[case] error: bool, #[case] text: &str) {
        let line = json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"t1","content":content,"is_error":error}]}})
        .to_string();
        assert_eq!(
            Transcript::default().read(&line),
            [Entry::Result(text.into())]
        );
    }

    #[test]
    fn one_response_in_several_blocks_is_counted_once() {
        let mut t = Transcript::default();
        t.read(&assistant(
            "m1",
            None,
            json!({"type":"thinking","thinking":"a"}),
            5,
        ));
        t.read(&assistant(
            "m1",
            None,
            tool("Read", json!({"file_path":"a"})),
            9,
        ));
        t.read(&assistant("m2", None, json!({"type":"text","text":"b"}), 4));
        let meter = t.meter();
        assert_eq!((meter.turns, meter.tool_calls), (2, 1));
        assert_eq!(meter.input_tokens, 4);
        assert_eq!(meter.cache_write_tokens, 200);
        assert_eq!(meter.cache_read_tokens, 2000);
        assert_eq!(meter.output_tokens, 13);
        assert_eq!(meter.context_tokens, 1102);
        assert_eq!((meter.context_window, meter.cost_usd), (0, None));
    }

    #[test]
    fn a_subagent_counts_in_the_tokens_and_not_in_the_context() {
        let mut t = Transcript::default();
        t.read(&assistant("m1", None, json!({"type":"text","text":"a"}), 1));
        let sub = json!({"type":"assistant","parent_tool_use_id":"t9","message":{"id":"s1",
            "content":[{"type":"text","text":"x"}],"usage":{"input_tokens":50_000,"output_tokens":7}}})
        .to_string();
        t.read(&sub);
        assert_eq!(t.meter().context_tokens, 1102);
        assert_eq!(t.meter().input_tokens, 50_002);
    }

    fn partial(parent: Option<&str>, event: Value) -> String {
        json!({"type": "stream_event", "parent_tool_use_id": parent, "event": event}).to_string()
    }

    fn started(id: &str) -> Value {
        json!({"type": "message_start", "message": {"id": id}})
    }

    fn ended(output: i64) -> Value {
        json!({"type": "message_delta", "usage": {"input_tokens": 2,
            "cache_creation_input_tokens": 100, "cache_read_input_tokens": 1000,
            "output_tokens": output}})
    }

    #[test]
    fn a_response_that_ends_says_what_it_spent() {
        let mut t = Transcript::default();
        assert!(t.read(&partial(None, started("m1"))).is_empty());
        t.read(&assistant("m1", None, json!({"type":"text","text":"a"}), 6));
        assert_eq!(t.response, "m1");
        assert_eq!(
            t.read(&partial(None, ended(115))),
            [Entry::Spent {
                response: "m1".into(),
                tokens: Tokens {
                    input: 2,
                    cache_read: 1000,
                    cache_write: 100,
                    output: 115
                }
            }]
        );
        assert_eq!(t.meter().output_tokens, 115);
        assert_eq!(t.meter().turns, 1);
    }

    #[test]
    fn a_subagent_streaming_at_once_keeps_its_own_response() {
        let mut t = Transcript::default();
        t.read(&partial(None, started("m1")));
        t.read(&partial(Some("t9"), started("s1")));
        let spent = t.read(&partial(None, ended(9)));
        assert!(matches!(&spent[..], [Entry::Spent { response, .. }] if response == "m1"));
    }

    #[test]
    fn an_end_of_an_unknown_response_is_ignored() {
        assert!(
            Transcript::default()
                .read(&partial(None, ended(9)))
                .is_empty()
        );
    }

    #[test]
    fn a_tool_result_belongs_to_no_response() {
        let mut t = Transcript::default();
        t.read(&assistant("m1", None, json!({"type":"text","text":"a"}), 1));
        t.read(&json!({"type":"user","message":{"content":[]}}).to_string());
        assert_eq!(t.response, "");
    }

    #[test]
    fn the_end_gives_the_final_figures() {
        let mut t = Transcript::default();
        t.read(&assistant("m1", None, json!({"type":"text","text":"a"}), 1));
        let end = json!({"type":"result","subtype":"success","is_error":false,"result":"42",
            "total_cost_usd":0.25,
            "modelUsage":{
                "big":{"inputTokens":10,"outputTokens":184,"cacheReadInputTokens":30,"cacheCreationInputTokens":8,"contextWindow":1_000_000},
                "small":{"inputTokens":1,"outputTokens":2,"cacheReadInputTokens":3,"cacheCreationInputTokens":4,"contextWindow":200_000}}})
        .to_string();
        t.model = "big".into();
        t.read(&end);
        let meter = t.meter();
        assert_eq!(meter.cost_usd, Some(0.25));
        assert_eq!(meter.context_window, 1_000_000);
        assert_eq!(meter.input_tokens, 11);
        assert_eq!(meter.output_tokens, 186);
        assert_eq!(meter.cache_read_tokens, 33);
        assert_eq!(meter.cache_write_tokens, 12);
        assert_eq!(meter.turns, 1);
        assert_eq!(t.verdict, Some(Verdict::Answered("42".into())));
    }

    #[rstest]
    #[case(json!({"type":"result","subtype":"success","is_error":true,"result":"Not logged in"}), "Not logged in")]
    #[case(json!({"type":"result","subtype":"error_max_turns","is_error":true}), "error_max_turns")]
    fn an_end_in_error_says_why(#[case] line: Value, #[case] why: &str) {
        let mut t = Transcript::default();
        t.read(&line.to_string());
        assert_eq!(t.verdict, Some(Verdict::Failed(why.into())));
    }

    #[test]
    fn thinking_that_has_no_text_yet_only_changes_the_activity() {
        let mut t = Transcript::default();
        let entries =
            t.read(r#"{"type":"system","subtype":"thinking_tokens","estimated_tokens":150}"#);
        assert!(entries.is_empty());
        assert_eq!(t.activity, "Thinking");
    }

    #[rstest]
    #[case("", "--strict-mcp-config")]
    #[case("claude-sonnet-5-5", "--model 'claude-sonnet-5-5'")]
    #[case("a'b", "--model 'a'\\''b'")]
    fn the_headless_command_streams_and_quotes_the_model(#[case] model: &str, #[case] end: &str) {
        let command = headless_command(model);
        assert!(command.starts_with("claude -p --output-format stream-json --verbose"));
        assert!(
            command.contains(" --include-partial-messages "),
            "{command}"
        );
        assert!(command.ends_with(end), "{command}");
    }

    fn limits(five: (f64, i64), week: (f64, i64)) -> String {
        json!({"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{
            "five_hour":{"utilization":five.0,"resetsAt":five.1},
            "seven_day":{"utilization":week.0,"resetsAt":week.1}}}})
        .to_string()
    }

    #[rstest]
    #[case::one_report(&[(0.40, 1)], 0.40, 0.0)]
    #[case::the_level_rose(&[(0.40, 1), (0.42, 1), (0.43, 1)], 0.43, 0.03)]
    #[case::the_window_reset(&[(0.90, 1), (0.92, 1), (0.01, 2)], 0.01, 0.03)]
    #[case::a_late_report_is_lower(&[(0.40, 1), (0.39, 1), (0.40, 1)], 0.40, 0.0)]
    fn the_quota_is_what_the_run_saw_the_subscription_spend(
        #[case] reports: &[(f64, i64)],
        #[case] used: f64,
        #[case] spent: f64,
    ) {
        let mut t = Transcript::default();
        for &five in reports {
            assert!(t.read(&limits(five, (0.1, 9))).is_empty());
        }
        let five = t.meter().quota.unwrap().five_hour.unwrap();
        assert!((five.used - used).abs() < 1e-9, "{five:?}");
        assert!((five.spent - spent).abs() < 1e-9, "{five:?}");
    }

    #[test]
    fn a_run_that_hears_of_no_limit_has_no_quota() {
        let mut t = Transcript::default();
        t.read(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"}}"#);
        assert_eq!(t.meter().quota, None);
    }

    #[rstest]
    #[case("not json")]
    #[case("{}")]
    #[case(r#"{"type":"rate_limit_event"}"#)]
    fn anything_else_is_ignored(#[case] line: &str) {
        let mut t = Transcript::default();
        assert!(t.read(line).is_empty());
        assert_eq!(t.verdict, None);
    }
}
