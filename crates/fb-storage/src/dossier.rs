use crate::unit_journal::{Kind, Record};
use crate::unit_run::UnitRun;
use crate::work::{Factory, Handoff, Unit};

pub const DOSSIER_LIMIT: usize = 300_000;

pub struct DossierSource<'a> {
    pub unit: &'a Unit,
    pub factory: Option<&'a Factory>,
    pub runs: &'a [UnitRun],
    pub records: &'a [Record],
    pub handoffs: &'a [Handoff],
}

const REQUEST_CUT: usize = 50_000;
const ERROR_CUT: usize = 2_000;
const CHANGES_CUT: usize = 20_000;
const OMISSION_ROOM: usize = 100;

#[must_use]
pub fn dossier(source: &DossierSource<'_>) -> String {
    let mut head = vec![unit_section(source.unit)];
    head.extend(source.factory.map(factory_section));
    head.push(runs_section(source.runs));
    head.push(handoffs_section(source.handoffs));
    let head = head.join("\n\n");
    let room = DOSSIER_LIMIT.saturating_sub(head.len() + OMISSION_ROOM);
    format!("{head}\n\n{}", journal_section(source.records, room))
}

fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        None => text.to_owned(),
        Some((at, _)) => format!(
            "{} [{} characters cut]",
            &text[..at],
            text[at..].chars().count()
        ),
    }
}

fn or_none(text: &str) -> &str {
    if text.is_empty() { "(none)" } else { text }
}

fn unit_section(unit: &Unit) -> String {
    format!(
        "## Unit of work\nTitle: {}\nState: {}\nReason: {}\n### Request\n{}",
        unit.title,
        unit.state.map_or("on a workbench", |state| state.as_str()),
        or_none(&cut(&unit.reason, ERROR_CUT)),
        or_none(&cut(&unit.request, REQUEST_CUT)),
    )
}

fn factory_section(factory: &Factory) -> String {
    let mut lines = vec![format!("## Factory {}", factory.name)];
    for entry in &factory.entries {
        lines.push(format!(
            "### Entry {} ({}), feeds {}",
            entry.name,
            entry.kind.as_str(),
            factory
                .line_fed_by(entry)
                .map_or_else(|| "nothing".to_owned(), |id| line_name(factory, &id)),
        ));
    }
    for line in &factory.lines {
        let harness = line.harness.map_or("", |harness| harness.as_str());
        let model = if line.model.is_empty() {
            "default model"
        } else {
            &line.model
        };
        let next: Vec<String> = line.next.iter().map(|id| line_name(factory, id)).collect();
        lines.push(format!(
            "### Line {} ({} {harness}, {model}), next: {}\n{}",
            line.name,
            line.kind.as_str(),
            or_none(&next.join(", ")),
            or_none(&line.body),
        ));
    }
    for exit in &factory.exits {
        let from: Vec<String> = exit
            .line_ids
            .iter()
            .map(|id| line_name(factory, id))
            .collect();
        lines.push(format!(
            "### Exit {} ({}), fed by {}\n{}",
            exit.name,
            exit.kind.as_str(),
            or_none(&from.join(", ")),
            or_none(&exit.body),
        ));
    }
    lines.join("\n")
}

fn line_name(factory: &Factory, id: &str) -> String {
    factory
        .lines
        .iter()
        .find(|line| line.automation_id == id)
        .map_or_else(|| id.to_owned(), |line| line.name.clone())
}

fn runs_section(runs: &[UnitRun]) -> String {
    let mut lines = vec!["## Runs".to_owned()];
    for (number, run) in runs.iter().enumerate() {
        let meter = &run.meter;
        let duration = run.ended_at.map_or_else(
            || "still running".to_owned(),
            |ended| format!("{} s", (ended - run.started_at).num_seconds()),
        );
        let cost = meter
            .cost_usd
            .map_or_else(|| "unknown".to_owned(), |cost| format!("${cost:.2}"));
        lines.push(format!(
            "Run {} · {} · {} · {} · {duration} · {} turns · {} tool calls · tokens {} input, \
             {} cache write, {} cache read, {} output · context {} of {} · cost {cost}",
            number + 1,
            run.line_name,
            run.model,
            run.status.as_str(),
            meter.turns,
            meter.tool_calls,
            meter.input_tokens,
            meter.cache_write_tokens,
            meter.cache_read_tokens,
            meter.output_tokens,
            meter.context_tokens,
            meter.context_window,
        ));
        if !run.error.is_empty() {
            lines.push(format!("  Error: {}", cut(&run.error, ERROR_CUT)));
        }
    }
    lines.join("\n")
}

fn handoffs_section(handoffs: &[Handoff]) -> String {
    let mut lines = vec!["## Handoffs".to_owned()];
    for handoff in handoffs {
        lines.push(format!(
            "{} · {} by {} · state {} · {}",
            handoff.at.to_rfc3339(),
            handoff.direction.as_str(),
            handoff.user_id,
            handoff.state.map_or("none", |state| state.as_str()),
            or_none(&cut(&handoff.reason, ERROR_CUT)),
        ));
    }
    if handoffs.is_empty() {
        lines.push("(none)".to_owned());
    }
    lines.join("\n")
}

fn limit_of(record: &Record) -> usize {
    match record.kind {
        Kind::Thought | Kind::Setup | Kind::Opened | Kind::Received => 1_000,
        Kind::Action => 400,
        Kind::Result if record.text.starts_with("Error:") => ERROR_CUT,
        Kind::Result => 500,
        Kind::Prompt | Kind::Output | Kind::Failed => 4_000,
        Kind::Changes => CHANGES_CUT,
        Kind::Sent | Kind::Taken | Kind::Moved | Kind::State => 1_000,
    }
}

fn omission_rank(kind: Kind) -> Option<u8> {
    match kind {
        Kind::Thought | Kind::Action | Kind::Result => Some(0),
        Kind::Received | Kind::Sent | Kind::Taken | Kind::State | Kind::Failed => None,
        _ => Some(1),
    }
}

fn entry_of(record: &Record) -> String {
    let change = record
        .to_state
        .filter(|_| record.from_state != record.to_state)
        .map_or_else(String::new, |state| format!(" -> {}", state.as_str()));
    let text = cut(&record.text, limit_of(record));
    format!(
        "### {} · {}{change} · {}\n{text}",
        record.at.to_rfc3339(),
        record.kind.as_str(),
        record.actor,
    )
}

fn journal_section(records: &[Record], room: usize) -> String {
    let latest_changes = records.iter().rposition(|r| r.kind == Kind::Changes);
    let entries: Vec<(Kind, String)> = records
        .iter()
        .enumerate()
        .filter(|(at, record)| record.kind != Kind::Changes || Some(*at) == latest_changes)
        .map(|(_, record)| (record.kind, entry_of(record)))
        .collect();
    let mut size: usize = entries.iter().map(|(_, entry)| entry.len() + 1).sum();
    let mut kept = vec![true; entries.len()];
    let mut omitted = 0;
    for rank in [0, 1] {
        for (at, (kind, entry)) in entries.iter().enumerate() {
            if size <= room {
                break;
            }
            if omission_rank(*kind) == Some(rank) {
                kept[at] = false;
                size -= entry.len() + 1;
                omitted += 1;
            }
        }
    }
    let mut lines = vec!["## Journal".to_owned()];
    if omitted > 0 {
        lines.push(format!("({omitted} records left out to fit)"));
    }
    lines.extend(
        entries
            .into_iter()
            .zip(kept)
            .filter_map(|((_, entry), kept)| kept.then_some(entry)),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use fb_workbench::Meter;

    use super::*;
    use crate::unit_run::{Given, RunStatus};
    use crate::work::{Direction, Entry, Exit, Harness, Line, LineKind, Place, UnitState};

    fn unit() -> Unit {
        let now = Utc::now();
        Unit {
            id: "u".into(),
            project_id: "p".into(),
            title: "Add a login page".into(),
            request: "Please add a login page".into(),
            branch: String::new(),
            place: Place::Factory,
            holder: String::new(),
            factory_id: "f".into(),
            line_id: "l".into(),
            node_id: String::new(),
            state: Some(UnitState::Stalled),
            reason: "tests failed".into(),
            created_by: "ana".into(),
            created_at: now,
            updated_at: now,
        }
    }

    fn factory() -> Factory {
        let now = Utc::now();
        let entry = Entry::parse("e", "manual", "Desk", "l").unwrap();
        let mut exit = Exit::parse("x", "pull_request", "Ship", &["l".to_owned()]).unwrap();
        exit.body = "Reject untested changes".into();
        Factory {
            id: "f".into(),
            project_id: "p".into(),
            name: "Web".into(),
            entries: vec![entry],
            exits: vec![exit],
            lines: vec![Line {
                kind: LineKind::Agent,
                body: "Write the code".into(),
                harness: Some(Harness::ClaudeCode),
                model: "claude-opus-5-5".into(),
                ..Line::workflow("l", "Coder")
            }],
            created_by: "ana".into(),
            created_at: now,
            updated_at: now,
        }
    }

    fn run(status: RunStatus, error: &str) -> UnitRun {
        UnitRun {
            id: "r".into(),
            unit_id: "u".into(),
            factory_id: "f".into(),
            line_id: "l".into(),
            line_name: "Coder".into(),
            exit_id: String::new(),
            model: "claude-opus-5-5".into(),
            status,
            paused: false,
            activity: String::new(),
            sandbox_id: String::new(),
            given: Given::default(),
            meter: Meter {
                turns: 7,
                tool_calls: 9,
                cost_usd: Some(1.5),
                ..Meter::default()
            },
            error: error.into(),
            started_at: Utc::now(),
            ended_at: None,
        }
    }

    fn record(kind: Kind, text: &str) -> Record {
        Record::about(&unit(), kind, "Coder", text)
    }

    fn built(records: &[Record]) -> String {
        dossier(&DossierSource {
            unit: &unit(),
            factory: Some(&factory()),
            runs: &[
                run(RunStatus::Succeeded, ""),
                run(RunStatus::Failed, "sandbox died"),
            ],
            records,
            handoffs: &[Handoff {
                id: "h".into(),
                unit_id: "u".into(),
                direction: Direction::Take,
                user_id: "bob".into(),
                at: Utc::now(),
                factory_id: "f".into(),
                line_id: "l".into(),
                node_id: String::new(),
                state: Some(UnitState::Stalled),
                reason: "stuck".into(),
            }],
        })
    }

    #[test]
    fn it_holds_the_request_the_factory_the_runs_the_handoffs_and_the_journal() {
        let text = built(&[record(Kind::Failed, "tests failed hard")]);
        for part in [
            "Add a login page",
            "Please add a login page",
            "Write the code",
            "claude-opus-5-5",
            "Desk",
            "Reject untested changes",
            "succeeded",
            "failed",
            "sandbox died",
            "7 turns",
            "$1.50",
            "take by bob",
            "stuck",
            "tests failed hard",
        ] {
            assert!(text.contains(part), "missing {part:?} in:\n{text}");
        }
    }

    #[test]
    fn a_long_text_is_cut_and_says_by_how_much() {
        let text = built(&[record(Kind::Thought, &"x".repeat(1500))]);
        assert!(text.contains("[500 characters cut]"));
        assert!(!text.contains(&"x".repeat(1001)));
    }

    #[test]
    fn an_error_result_keeps_more_than_a_result() {
        let fine = built(&[record(Kind::Result, &"y".repeat(1500))]);
        let error = built(&[record(
            Kind::Result,
            &format!("Error: {}", "z".repeat(1500)),
        )]);
        assert!(!fine.contains(&"y".repeat(501)));
        assert!(error.contains(&"z".repeat(1500)));
    }

    #[test]
    fn only_the_latest_changes_are_kept() {
        let text = built(&[
            record(Kind::Changes, "diff of the first try"),
            record(Kind::Changes, "diff of the last try"),
        ]);
        assert!(!text.contains("diff of the first try"));
        assert!(text.contains("diff of the last try"));
    }

    #[test]
    fn a_long_journal_drops_the_oldest_steps_first_and_keeps_failures() {
        let mut records = vec![record(Kind::Failed, "the first failure")];
        records.push(record(Kind::Output, "an early answer"));
        records.extend(
            (0..1000).map(|n| record(Kind::Thought, &format!("{n:04}{}", "t".repeat(990)))),
        );
        let text = built(&records);
        assert!(text.len() <= DOSSIER_LIMIT, "{}", text.len());
        assert!(text.contains("the first failure"));
        assert!(text.contains("an early answer"));
        assert!(!text.contains("0000ttt"));
        assert!(text.contains("0999ttt"));
        assert!(text.contains("records left out"));
    }
}
