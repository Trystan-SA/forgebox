//! What the engine writes in each journal row, and how a run's state is
//! rebuilt from the rows (specs 15.1.2, 15.2.6).
//!
//! The state of a run after step N comes from steps 1 to N and nothing else:
//! [`RunState::replay`] is the only way the engine learns the conversation,
//! whether it just started, resumes on another worker, or applies the step it
//! has just written.

use fb_sdk::{Message, ToolCall, ToolResult};
use fb_storage::{NewStep, StepRecord, StepStatus, StepType};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::events::Cost;

/// Input of an LLM response step: the request sent, by reference to the
/// journal for the messages (specs 15.1.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LlmInput {
    pub model: String,
    pub max_tokens: i64,
    /// Names of the tools offered.
    pub tools: Vec<String>,
    /// The messages are those rebuilt from the steps up to this position.
    pub history_through: i64,
}

/// Output of an LLM response step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LlmOutput {
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
    pub stop_reason: String,
}

/// Input of a tool call step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ToolInput {
    pub tool_call_id: String,
    pub name: String,
    pub input: Value,
}

/// How a tool call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolOutcome {
    /// The sandbox ran the tool (its result may still be an error result).
    Executed,
    /// The sandbox could not run the tool.
    ExecutionError,
    /// The permission check refused the call.
    PermissionDenied,
    /// A person (or the timeout) declined it.
    Declined,
    /// In doubt after an interruption and destructive: not run again without
    /// a human decision (specs 15.4.4).
    NotRerun,
}

/// Output of a tool call step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub outcome: ToolOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
}

/// Input of a permission decision step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PermissionInput {
    pub tool_call_id: String,
    pub tool: String,
    pub user_id: String,
}

/// Output of a permission decision step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PermissionOutput {
    pub allowed: bool,
    pub reason: String,
}

/// Input of a human decision step: the question asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DecisionInput {
    pub approval_id: String,
    pub tool_call_id: String,
    pub tool: String,
    pub input: Value,
}

/// Output of a human decision step: who answered and what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DecisionOutput {
    pub approved: bool,
    pub decided_by: Option<String>,
    pub timed_out: bool,
}

/// What a control step records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ControlEvent {
    /// A worker began the run.
    Start,
    /// A worker continued an interrupted run.
    Resume,
    /// The run was cut short.
    Interruption,
}

/// Output of a control step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ControlOutput {
    pub event: ControlEvent,
    /// Who or what caused it, for an interruption (`worker_lost`,
    /// `orchestrator`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    pub reason: String,
}

pub(crate) fn encode<T: Serialize>(context: &'static str, value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(Error::payload(context))
}

fn decode<T: for<'de> Deserialize<'de>>(
    task_id: &str,
    position: i64,
    what: &'static str,
    value: Option<&Value>,
) -> Result<T> {
    let value = value
        .ok_or_else(|| Error::journal(task_id, format!("step {position}: {what} is empty")))?;
    serde_json::from_value(value.clone())
        .map_err(|e| Error::journal(task_id, format!("step {position}: {what}: {e}")))
}

/// A tool call of the current turn and what is known about it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CallState {
    pub call: ToolCall,
    /// Set once a finished tool call step exists.
    pub result: Option<ToolResult>,
    /// A started row exists without a finished one: the tool may have run
    /// (specs 15.2.3).
    pub in_doubt: bool,
}

/// The tool calls of the last LLM response, until all have results.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OpenTurn {
    pub calls: Vec<CallState>,
}

/// The state of a run, rebuilt from its journal.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunState {
    task_id: String,
    /// The conversation so far, as sent to the provider.
    pub messages: Vec<Message>,
    /// Tool calls waiting for results.
    pub open: Option<OpenTurn>,
    /// The text of an LLM response that asked for no tool: the run is done.
    pub final_output: Option<String>,
    /// Tokens and cost of every step, across workers.
    pub cost: Cost,
    /// Tool calls the sandbox ran.
    pub tool_uses: usize,
    /// LLM responses since the last start or resume.
    pub iterations: usize,
    /// Position of the last step applied.
    pub last_position: i64,
}

impl RunState {
    /// State of a run that has no step yet.
    pub(crate) fn new(task_id: &str, prompt: &str) -> Self {
        Self {
            task_id: task_id.to_owned(),
            messages: vec![Message {
                role: "user".into(),
                content: prompt.to_owned(),
                ..Message::default()
            }],
            open: None,
            final_output: None,
            cost: Cost::default(),
            tool_uses: 0,
            iterations: 0,
            last_position: 0,
        }
    }

    /// Rebuilds the state from the whole journal.
    pub(crate) fn replay(task_id: &str, prompt: &str, steps: &[StepRecord]) -> Result<Self> {
        let mut state = Self::new(task_id, prompt);
        for record in steps {
            state.apply(record.position, &record.step)?;
        }
        Ok(state)
    }

    /// Applies one step. Steps must arrive in position order.
    pub(crate) fn apply(&mut self, position: i64, step: &NewStep) -> Result<()> {
        if position <= self.last_position {
            return Err(Error::journal(
                &self.task_id,
                format!("step {position} after step {}", self.last_position),
            ));
        }
        self.last_position = position;
        match (step.step_type, step.status) {
            (StepType::Control, StepStatus::Finished) => {
                let out: ControlOutput = decode(
                    &self.task_id,
                    position,
                    "control output",
                    step.output.as_ref(),
                )?;
                if matches!(out.event, ControlEvent::Start | ControlEvent::Resume) {
                    self.iterations = 0;
                }
            }
            (StepType::LlmResponse, StepStatus::Finished) => {
                let out: LlmOutput =
                    decode(&self.task_id, position, "llm output", step.output.as_ref())?;
                self.cost.input_tokens += step.tokens_in;
                self.cost.output_tokens += step.tokens_out;
                self.cost.total_cost += step.cost;
                self.iterations += 1;
                if out.tool_calls.is_empty() {
                    self.final_output = Some(out.content);
                    self.open = None;
                } else {
                    self.messages.push(Message {
                        role: "assistant".into(),
                        content: out.content,
                        tool_calls: out.tool_calls.clone(),
                        ..Message::default()
                    });
                    self.open = Some(OpenTurn {
                        calls: out
                            .tool_calls
                            .into_iter()
                            .map(|call| CallState {
                                call,
                                result: None,
                                in_doubt: false,
                            })
                            .collect(),
                    });
                }
            }
            (StepType::ToolCall, status) => self.apply_tool_call(position, step, status)?,
            // Permission and human decisions, skills and workflow nodes do
            // not change the conversation.
            _ => {}
        }
        Ok(())
    }

    fn apply_tool_call(&mut self, position: i64, step: &NewStep, status: StepStatus) -> Result<()> {
        let input: ToolInput = decode(&self.task_id, position, "tool input", Some(&step.input))?;
        let task_id = self.task_id.clone();
        let turn = self.open.as_mut().ok_or_else(|| {
            Error::journal(
                &task_id,
                format!("step {position}: tool call outside a turn"),
            )
        })?;
        let slot = turn
            .calls
            .iter_mut()
            .find(|c| c.call.id == input.tool_call_id)
            .ok_or_else(|| {
                Error::journal(
                    &task_id,
                    format!("step {position}: unknown tool call {}", input.tool_call_id),
                )
            })?;
        match status {
            StepStatus::Started => slot.in_doubt = true,
            StepStatus::Finished => {
                let out: ToolOutput =
                    decode(&task_id, position, "tool output", step.output.as_ref())?;
                slot.in_doubt = false;
                slot.result = Some(ToolResult {
                    tool_call_id: input.tool_call_id,
                    content: out.content,
                    is_error: out.is_error,
                });
                if out.outcome == ToolOutcome::Executed {
                    self.tool_uses += 1;
                }
            }
        }
        if turn.calls.iter().all(|c| c.result.is_some()) {
            let tool_results = turn.calls.iter().filter_map(|c| c.result.clone()).collect();
            self.messages.push(Message {
                role: "user".into(),
                tool_results,
                ..Message::default()
            });
            self.open = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use serde_json::json;

    use super::*;

    pub(crate) fn step(
        ty: StepType,
        status: StepStatus,
        input: Value,
        output: Option<Value>,
    ) -> NewStep {
        NewStep {
            task_id: "t".into(),
            step_type: ty,
            status,
            parent_position: None,
            started_position: None,
            triggered_by: "test".into(),
            worker_id: "w".into(),
            started_at: Utc::now(),
            ended_at: None,
            input,
            output,
            tokens_in: 0,
            tokens_out: 0,
            cost: 0.0,
        }
    }

    fn rec(position: i64, step: NewStep) -> StepRecord {
        StepRecord { position, step }
    }

    fn control(event: &str) -> NewStep {
        step(
            StepType::Control,
            StepStatus::Finished,
            json!({}),
            Some(json!({"event": event, "reason": "r"})),
        )
    }

    fn llm(content: &str, calls: &[(&str, &str)]) -> NewStep {
        let tool_calls: Vec<Value> = calls
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name, "input": {}}))
            .collect();
        let mut s = step(
            StepType::LlmResponse,
            StepStatus::Finished,
            json!({}),
            Some(json!({"content": content, "tool_calls": tool_calls, "stop_reason": "x"})),
        );
        s.tokens_in = 3;
        s.tokens_out = 2;
        s
    }

    fn tool(id: &str, status: StepStatus, outcome: Option<&str>) -> NewStep {
        step(
            StepType::ToolCall,
            status,
            json!({"tool_call_id": id, "name": "bash", "input": {}}),
            outcome
                .map(|o| json!({"content": format!("out-{id}"), "is_error": false, "outcome": o})),
        )
    }

    #[test]
    fn empty_journal_is_the_prompt() {
        let state = RunState::replay("t", "hello", &[]).unwrap();
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.messages[0].role, "user");
        assert_eq!(state.messages[0].content, "hello");
        assert!(state.open.is_none() && state.final_output.is_none());
    }

    #[test]
    fn full_turn_becomes_assistant_and_user_messages() {
        let steps = [
            rec(1, control("start")),
            rec(2, llm("calling", &[("a", "bash"), ("b", "bash")])),
            rec(3, tool("a", StepStatus::Started, None)),
            rec(4, tool("a", StepStatus::Finished, Some("executed"))),
            rec(
                5,
                tool("b", StepStatus::Finished, Some("permission_denied")),
            ),
        ];
        let state = RunState::replay("t", "p", &steps).unwrap();
        assert!(state.open.is_none());
        assert_eq!(state.messages.len(), 3);
        assert_eq!(state.messages[1].role, "assistant");
        assert_eq!(state.messages[1].tool_calls.len(), 2);
        let results = &state.messages[2].tool_results;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].tool_call_id, "a");
        assert_eq!(results[0].content, "out-a");
        assert_eq!(results[1].tool_call_id, "b");
        assert_eq!(state.tool_uses, 1, "only executed calls count");
        assert_eq!(state.cost.input_tokens, 3);
        assert_eq!(state.cost.output_tokens, 2);
        assert_eq!(state.iterations, 1);
        assert_eq!(state.last_position, 5);
    }

    #[test]
    fn started_without_finished_is_in_doubt() {
        let steps = [
            rec(1, llm("c", &[("a", "bash"), ("b", "bash")])),
            rec(2, tool("a", StepStatus::Finished, Some("executed"))),
            rec(3, tool("b", StepStatus::Started, None)),
        ];
        let state = RunState::replay("t", "p", &steps).unwrap();
        let turn = state.open.unwrap();
        assert!(turn.calls[0].result.is_some() && !turn.calls[0].in_doubt);
        assert!(turn.calls[1].result.is_none() && turn.calls[1].in_doubt);
    }

    #[test]
    fn a_second_started_row_after_resume_is_still_in_doubt_until_finished() {
        let steps = [
            rec(1, llm("c", &[("a", "bash")])),
            rec(2, tool("a", StepStatus::Started, None)),
            rec(3, control("resume")),
            rec(4, tool("a", StepStatus::Started, None)),
            rec(5, tool("a", StepStatus::Finished, Some("executed"))),
        ];
        let state = RunState::replay("t", "p", &steps).unwrap();
        assert!(state.open.is_none());
        assert_eq!(state.messages.len(), 3);
    }

    #[test]
    fn llm_without_tools_is_final() {
        let steps = [rec(1, llm("done", &[]))];
        let state = RunState::replay("t", "p", &steps).unwrap();
        assert_eq!(state.final_output.as_deref(), Some("done"));
        assert_eq!(state.messages.len(), 1);
    }

    #[test]
    fn iterations_count_since_the_last_start_or_resume() {
        let steps = [
            rec(1, control("start")),
            rec(2, llm("a", &[("a", "bash")])),
            rec(3, tool("a", StepStatus::Finished, Some("executed"))),
            rec(4, llm("b", &[("b", "bash")])),
            rec(5, tool("b", StepStatus::Finished, Some("executed"))),
            rec(6, control("interruption")),
        ];
        let state = RunState::replay("t", "p", &steps).unwrap();
        assert_eq!(state.iterations, 2);
        let mut more = steps.to_vec();
        more.push(rec(7, control("resume")));
        let state = RunState::replay("t", "p", &more).unwrap();
        assert_eq!(state.iterations, 0);
        assert_eq!(state.cost.input_tokens, 6, "cost spans the whole journal");
    }

    #[test]
    fn inconsistent_journals_are_rejected() {
        let orphan = [rec(1, tool("a", StepStatus::Finished, Some("executed")))];
        assert!(matches!(
            RunState::replay("t", "p", &orphan),
            Err(Error::Journal { .. })
        ));
        let unknown = [
            rec(1, llm("c", &[("a", "bash")])),
            rec(2, tool("zzz", StepStatus::Started, None)),
        ];
        assert!(RunState::replay("t", "p", &unknown).is_err());
        let backwards = [rec(2, control("start")), rec(1, control("resume"))];
        assert!(RunState::replay("t", "p", &backwards).is_err());
        let bad_payload = [rec(
            1,
            step(
                StepType::LlmResponse,
                StepStatus::Finished,
                json!({}),
                Some(json!({"nope": 1})),
            ),
        )];
        assert!(RunState::replay("t", "p", &bad_payload).is_err());
        let missing_output = [rec(
            1,
            step(StepType::LlmResponse, StepStatus::Finished, json!({}), None),
        )];
        assert!(RunState::replay("t", "p", &missing_output).is_err());
    }

    #[test]
    fn decisions_do_not_change_the_conversation() {
        let steps = [
            rec(
                1,
                step(
                    StepType::PermissionDecision,
                    StepStatus::Finished,
                    json!({}),
                    Some(json!({"allowed": true, "reason": ""})),
                ),
            ),
            rec(
                2,
                step(
                    StepType::HumanDecision,
                    StepStatus::Finished,
                    json!({}),
                    None,
                ),
            ),
        ];
        let state = RunState::replay("t", "p", &steps).unwrap();
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.last_position, 2);
    }
}
