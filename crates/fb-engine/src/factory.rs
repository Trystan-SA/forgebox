use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use fb_storage::{
    FactoryStore, Given, Harness, Line, LineKind, MAX_RECORD_TEXT, Note, Progress, ProjectStore,
    RunEnd, RunStatus, Signal, Then, Unit, UnitJournal, UnitRun, UnitRuns, UnitStore,
};
use fb_workbench::{
    Agent, CLAUDE_TOKEN_VARIABLE, Checked, Checkout, ClaudeTokens, Connections, Entry, Plan,
    Sandbox, SandboxSpec, Token, Transcript, Verdict, headless_command, reason,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct Settings {
    pub image: String,
    pub allowed_domains: Vec<String>,
    pub run_limit: Duration,
    pub report_every: Duration,
    pub lost_after: Duration,
}

pub struct Executor {
    pub runs: Arc<dyn UnitRuns>,
    pub journal: Arc<dyn UnitJournal>,
    pub units: Arc<dyn UnitStore>,
    pub factories: Arc<dyn FactoryStore>,
    pub projects: Arc<dyn ProjectStore>,
    pub sandbox: Arc<dyn Sandbox>,
    pub checkout: Arc<dyn Checkout>,
    pub connections: Arc<dyn Connections>,
    pub claude: Arc<dyn ClaudeTokens>,
    pub settings: Settings,
}

const RECONNECT: &str = "Connect Claude again, then take this unit and send it again";
const NO_CLAUDE: &str =
    "Claude is not connected: connect Claude, then take this unit and send it again";
const REDACTED: &str = "[Claude token]";
const LOST: &str = "the worker running it was lost";
const LAST_LINE: &str = "The last line has finished";
const SEVERAL: &str = "Several lines follow, which cannot run together yet";
const STOPPING: &str = "ForgeBox stopped while the run was running";
const MARK_BASE: &str = "git update-ref refs/forgebox/base HEAD";
const CHANGES: &str = "git add -A -N . && git diff refs/forgebox/base";
const CARRIED: &str = "git add -A -N . && git diff --binary refs/forgebox/base";
const APPLY: &str = "git apply --whitespace=nowarn";

fn runnable(line: &Line) -> bool {
    line.kind == LineKind::Agent && line.harness == Some(Harness::ClaudeCode)
}

fn after(lines: &[Line], line_id: &str) -> Then {
    let next = lines
        .iter()
        .find(|line| line.automation_id == line_id)
        .map_or(&[][..], |line| &line.next);
    match next {
        [] => Then::Wait(LAST_LINE.into()),
        [one] => match lines.iter().find(|line| &line.automation_id == one) {
            Some(line) if runnable(line) => Then::Run(one.clone()),
            Some(line) => Then::MoveAndWait(
                one.clone(),
                format!("The line {} cannot run yet", line.name),
            ),
            None => Then::Wait(LAST_LINE.into()),
        },
        _ => Then::Wait(SEVERAL.into()),
    }
}

fn bounded(text: &str) -> String {
    if text.trim().is_empty() {
        "(no output)".into()
    } else if text.len() > MAX_RECORD_TEXT {
        format!("({} bytes: longer than the journal keeps)", text.len())
    } else {
        storable(text)
    }
}

fn storable(text: &str) -> String {
    text.replace('\0', "\u{fffd}")
}

fn prompt(line: &Line, unit: &Unit, previous: &str) -> String {
    let mut text = format!("{}\n\n## Request\n{}", line.body, unit.request);
    if !previous.is_empty() {
        text.push_str("\n\n## Answer of the previous line\n");
        text.push_str(previous);
    }
    text
}

fn explained(why: String) -> String {
    if why.starts_with("Not logged in") || why.contains("authentication_error") {
        format!("{why}. {RECONNECT}")
    } else {
        why
    }
}

struct Job {
    claude: Token,
    unit: Unit,
    line: Line,
    lines: Vec<Line>,
}

#[derive(Default)]
struct Chain {
    sandbox: Option<String>,
    previous: String,
}

enum End {
    Answered(Box<Job>, String),
    Failed(String),
    Unwanted,
}

fn said(what: &str) -> impl Fn(fb_storage::Error) -> String + '_ {
    move |err| format!("{what}: {err}")
}

impl Executor {
    pub async fn run_next(&self, stop: &CancellationToken) -> fb_storage::Result<bool> {
        let Some(run) = self.runs.claim_run(None).await? else {
            return Ok(false);
        };
        let mut chain = Chain::default();
        let done = self.follow(run, &mut chain, stop).await;
        if let Some(sandbox) = chain.sandbox {
            self.discard(&sandbox).await;
        }
        done.map(|()| true)
    }

    pub async fn recover(&self) -> fb_storage::Result<()> {
        let secs = i64::try_from(self.settings.lost_after.as_secs()).unwrap_or(i64::MAX);
        for run in self.runs.lose_runs(secs, LOST).await? {
            if !run.sandbox_id.is_empty() {
                self.discard(&run.sandbox_id).await;
            }
        }
        Ok(())
    }

    async fn discard(&self, sandbox: &str) {
        if let Err(err) = self.sandbox.destroy(sandbox).await {
            tracing::warn!(sandbox = %sandbox, error = %err, "factory: sandbox not destroyed");
        }
    }

    async fn follow(
        &self,
        mut run: UnitRun,
        chain: &mut Chain,
        stop: &CancellationToken,
    ) -> fb_storage::Result<()> {
        loop {
            let (progress, seen) = watch::channel(Progress {
                model: run.model.clone(),
                sandbox_id: chain.sandbox.clone().unwrap_or_default(),
                ..Progress::default()
            });
            let end = tokio::select! {
                () = stop.cancelled() => End::Failed(STOPPING.into()),
                done = self.work(&run, chain, &progress) => match done {
                    Ok((job, answer)) => End::Answered(job, answer),
                    Err(cause) => End::Failed(cause),
                },
                lost = self.watch(&run.id, seen.clone()) => match lost {
                    Some(cause) => End::Failed(cause),
                    None => End::Unwanted,
                },
            };
            let meter = seen.borrow().meter.clone();
            let (status, error, then) = match end {
                End::Answered(job, answer) => {
                    chain.previous = answer;
                    let then = after(&job.lines, &run.line_id);
                    (RunStatus::Succeeded, String::new(), then)
                }
                End::Unwanted => (RunStatus::Stopped, String::new(), Then::Nothing),
                End::Failed(cause) => {
                    let cause = storable(&cause);
                    (RunStatus::Failed, cause.clone(), Then::Stall(cause))
                }
            };
            let end = RunEnd {
                status,
                error,
                meter,
                then,
            };
            match self.runs.finish_run(&run.id, &end).await? {
                Some(next) => run = next,
                None => return Ok(()),
            }
        }
    }

    async fn watch(&self, id: &str, mut seen: watch::Receiver<Progress>) -> Option<String> {
        let limit = self.settings.run_limit;
        let mut worked = Duration::ZERO;
        let mut frozen = false;
        let mut since = Instant::now();
        loop {
            let left = limit.saturating_sub(worked);
            let wait = if frozen {
                self.settings.report_every
            } else {
                self.settings.report_every.min(left)
            };
            tokio::select! {
                Ok(()) = seen.changed() => {}
                () = tokio::time::sleep(wait) => {}
            }
            let now = Instant::now();
            if !frozen {
                worked += now - since;
            }
            since = now;
            if worked >= limit {
                return Some(format!(
                    "the run was cut after {} minutes",
                    limit.as_secs() / 60
                ));
            }
            let mut progress = seen.borrow_and_update().clone();
            progress.activity = storable(&progress.activity);
            let paused = match self.runs.report_run(id, &progress).await {
                Ok(Signal::Proceed) => false,
                Ok(Signal::Pause) => true,
                Ok(Signal::Stop) => return None,
                Err(err) => return Some(format!("saving the run failed: {err}")),
            };
            let freeze = paused && progress.agent_working;
            if freeze != frozen {
                let done = if freeze {
                    self.sandbox.pause(&progress.sandbox_id).await
                } else {
                    self.sandbox.resume(&progress.sandbox_id).await
                };
                match done {
                    Ok(()) => frozen = freeze,
                    Err(err) => {
                        tracing::warn!(run = %id, error = %err, freeze, "factory: sandbox not paused or resumed");
                    }
                }
            }
        }
    }

    async fn work(
        &self,
        run: &UnitRun,
        chain: &mut Chain,
        progress: &watch::Sender<Progress>,
    ) -> Result<(Box<Job>, String), String> {
        let job = self.job(run).await?;
        let token = self
            .connections
            .token(Agent::Claude, &job.unit.created_by)
            .await
            .map_err(|err| format!("reading the GitHub connection failed: {err}"))?
            .ok_or("no GitHub connection: connect GitHub in Settings, under GitHub")?;
        let secrets = [token.expose(), job.claude.expose()];
        let clean = |text: String| reason(&text, &secrets);
        let sandbox = match &chain.sandbox {
            Some(sandbox) => sandbox.clone(),
            None => {
                chain.previous.clone_from(&run.given.answer);
                let sandbox = self
                    .prepare(&job, &token, chain, progress)
                    .await
                    .map_err(clean)?;
                self.restore(&sandbox, &run.given.changes)
                    .await
                    .map_err(clean)?;
                sandbox
            }
        };
        self.keep(run, &job, &sandbox, &chain.previous)
            .await
            .map_err(clean)?;
        let answer = self
            .converse(&job, &sandbox, &chain.previous, progress)
            .await
            .map_err(clean)?;
        let diff = self
            .sandbox
            .exec(&sandbox, CHANGES)
            .await
            .map_err(|err| format!("reading the changes failed: {err}"))?;
        if !diff.success {
            return Err(clean(format!(
                "reading the changes failed: {}",
                diff.output
            )));
        }
        if !diff.output.trim().is_empty() {
            let text = format!("Changes in the working copy:\n{}", diff.output);
            self.record(&job, Note::Output, &text).await?;
        }
        Ok((Box::new(job), answer))
    }

    async fn job(&self, run: &UnitRun) -> Result<Job, String> {
        let unit = self
            .units
            .get_unit(&run.unit_id)
            .await
            .map_err(said("reading the unit failed"))?
            .ok_or("unit of work not found")?;
        let lines = self
            .factories
            .get_factory(&run.factory_id)
            .await
            .map_err(said("reading the factory failed"))?
            .ok_or("factory not found")?
            .lines;
        let line = lines
            .iter()
            .find(|line| line.automation_id == run.line_id)
            .cloned()
            .ok_or("line not found")?;
        let claude = self
            .claude
            .token(&unit.created_by)
            .await
            .map_err(|err| format!("reading the Claude token failed: {err}"))?
            .ok_or(NO_CLAUDE)?;
        Ok(Job {
            claude,
            unit,
            line,
            lines,
        })
    }

    async fn prepare(
        &self,
        job: &Job,
        token: &Token,
        chain: &mut Chain,
        progress: &watch::Sender<Progress>,
    ) -> Result<String, String> {
        let doing = |activity: &str| progress.send_modify(|p| p.activity = activity.into());
        let text = |err: fb_workbench::Error| err.to_string();
        let project = self
            .projects
            .get_project(&job.unit.project_id)
            .await
            .map_err(said("reading the project failed"))?
            .ok_or("project not found")?;
        doing("Starting the sandbox");
        let spec = SandboxSpec {
            image: self.settings.image.clone(),
            domains: Agent::Claude
                .domains()
                .iter()
                .map(|domain| (*domain).to_owned())
                .chain(self.settings.allowed_domains.iter().cloned())
                .collect(),
            agent_homes: Vec::new(),
        };
        let sandbox = self.sandbox.create(&spec).await.map_err(text)?;
        chain.sandbox = Some(sandbox.clone());
        progress.send_modify(|p| p.sandbox_id.clone_from(&sandbox));
        doing("Cloning the repository");
        let checked: Checked = self
            .checkout
            .checkout(&project.repository, token)
            .await
            .map_err(text)?;
        let plan = Plan::of(&checked.root).map_err(|err| err.to_string())?;
        self.sandbox
            .copy_in(&sandbox, checked.path())
            .await
            .map_err(text)?;
        let marked = self.sandbox.exec(&sandbox, MARK_BASE).await.map_err(text)?;
        if !marked.success {
            return Err(format!("marking the clone failed: {}", marked.output));
        }
        self.sandbox
            .allow(&sandbox, &plan.domains)
            .await
            .map_err(text)?;
        if let Some(command) = &plan.install {
            doing(&format!("Installing: {command}"));
            let done = self.sandbox.exec(&sandbox, command).await.map_err(text)?;
            let printed = format!("$ {command}\n{}", done.output);
            self.record(job, Note::Setup, &printed).await?;
            if !done.success {
                return Err(format!("install failed: {}", done.output));
            }
        }
        Ok(sandbox)
    }

    async fn restore(&self, sandbox: &str, changes: &str) -> Result<(), String> {
        if changes.is_empty() {
            return Ok(());
        }
        let text = |err: fb_workbench::Error| err.to_string();
        let mut applying = self
            .sandbox
            .stream(sandbox, APPLY, changes, &[])
            .await
            .map_err(text)?;
        while applying.next_line().await.map_err(text)?.is_some() {}
        let done = applying.finish().await.map_err(text)?;
        if done.success {
            Ok(())
        } else {
            Err(format!(
                "the changes of the previous lines no longer apply: {}",
                done.output
            ))
        }
    }

    async fn keep(
        &self,
        run: &UnitRun,
        job: &Job,
        sandbox: &str,
        previous: &str,
    ) -> Result<(), String> {
        let diff = self
            .sandbox
            .exec(sandbox, CARRIED)
            .await
            .map_err(|err| format!("reading the changes failed: {err}"))?;
        if !diff.success {
            return Err(format!("reading the changes failed: {}", diff.output));
        }
        let clean = |text: &str| storable(&text.replace(job.claude.expose(), REDACTED));
        let given = Given {
            answer: clean(previous),
            changes: clean(&diff.output),
        };
        self.runs
            .keep_given(&run.id, &given)
            .await
            .map_err(said("saving what the run was given failed"))
    }

    async fn converse(
        &self,
        job: &Job,
        sandbox: &str,
        previous: &str,
        progress: &watch::Sender<Progress>,
    ) -> Result<String, String> {
        let text = |err: fb_workbench::Error| err.to_string();
        progress.send_modify(|p| p.activity = "Starting the agent".into());
        let given = prompt(&job.line, &job.unit, previous);
        self.record(job, Note::Prompt, &given).await?;
        let mut lines = self
            .sandbox
            .stream(
                sandbox,
                &headless_command(&job.line.model),
                &given,
                &[(
                    CLAUDE_TOKEN_VARIABLE.to_owned(),
                    job.claude.expose().to_owned(),
                )],
            )
            .await
            .map_err(text)?;
        progress.send_modify(|p| p.agent_working = true);
        let mut transcript = Transcript::default();
        while let Some(line) = lines.next_line().await.map_err(text)? {
            for entry in transcript.read(&line) {
                let (note, body) = match entry {
                    Entry::Thought(body) | Entry::Message(body) if body.trim().is_empty() => {
                        continue;
                    }
                    Entry::Thought(body) => (Note::Thought, body),
                    Entry::Message(body) => (Note::Output, body),
                    Entry::Action(body) => (Note::Action, body),
                    Entry::Result(body) => (Note::Result, body),
                };
                self.record(job, note, &body).await?;
            }
            progress.send_modify(|p| {
                if !transcript.model.is_empty() {
                    p.model.clone_from(&transcript.model);
                }
                if !transcript.activity.is_empty() {
                    p.activity.clone_from(&transcript.activity);
                }
                p.meter = transcript.meter();
            });
        }
        let end = lines.finish().await.map_err(text)?;
        progress.send_modify(|p| p.agent_working = false);
        match transcript.verdict {
            Some(Verdict::Answered(answer)) if end.success => {
                Ok(answer.replace(job.claude.expose(), REDACTED))
            }
            Some(Verdict::Failed(why)) => Err(explained(why)),
            _ => Err(format!(
                "the agent ended without saying it succeeded: {}",
                end.output
            )),
        }
    }

    async fn record(&self, job: &Job, note: Note, text: &str) -> Result<(), String> {
        let text = text.replace(job.claude.expose(), REDACTED);
        self.journal
            .note_unit(&job.unit.id, &job.line.name, note, &bounded(&text))
            .await
            .map(drop)
            .map_err(said("writing the journal failed"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use fb_storage::{
        MockFactoryStore, MockProjectStore, MockUnitJournal, MockUnitRuns, MockUnitStore, Place,
        Project, UnitState,
    };
    use fb_workbench::{Exec, Meter, MockCheckout, MockConnections, MockLines, MockSandbox, Root};
    use rstest::rstest;

    use super::*;

    const ANSWER: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"Done","total_cost_usd":0.5}"#;
    const THINKING: &str = r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"Hmm"},{"type":"tool_use","name":"Bash","input":{"command":"ls"}}],"usage":{"input_tokens":3}}}"#;

    #[derive(Default)]
    struct Seen {
        notes: Vec<(Note, String)>,
        ends: Vec<(String, RunStatus, String, Option<f64>)>,
        states: Vec<(UnitState, String)>,
        prompts: Vec<String>,
        destroyed: usize,
        created: usize,
        patches: Vec<String>,
        kept: Vec<(String, Given)>,
        moved: Vec<String>,
    }

    type Shared = Arc<Mutex<Seen>>;

    fn line(id: &str, next: &[&str]) -> Line {
        Line {
            kind: LineKind::Agent,
            body: format!("Instruction of {id}"),
            harness: Some(Harness::ClaudeCode),
            next: next.iter().map(|n| (*n).to_owned()).collect(),
            ..Line::workflow(id, id)
        }
    }

    fn unit() -> Unit {
        Unit {
            id: "u1".into(),
            project_id: "p1".into(),
            title: "T".into(),
            request: "Make it dark".into(),
            branch: String::new(),
            place: Place::Factory,
            holder: String::new(),
            factory_id: "f1".into(),
            line_id: "a".into(),
            node_id: String::new(),
            state: Some(UnitState::InProgress),
            reason: String::new(),
            created_by: "ana".into(),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    fn run(id: &str, line: &str) -> UnitRun {
        UnitRun {
            id: id.into(),
            unit_id: "u1".into(),
            factory_id: "f1".into(),
            line_id: line.into(),
            line_name: line.into(),
            model: String::new(),
            status: RunStatus::Running,
            paused: false,
            activity: String::new(),
            sandbox_id: String::new(),
            given: Given::default(),
            meter: Meter::default(),
            error: String::new(),
            started_at: chrono::Utc::now(),
            ended_at: None,
        }
    }

    struct World {
        lines: Vec<Line>,
        output: Vec<&'static str>,
        wanted: bool,
        journal_fails: bool,
        claude: bool,
        given: Given,
        applies: bool,
    }

    impl Default for World {
        fn default() -> Self {
            Self {
                lines: vec![line("a", &[])],
                output: vec![THINKING, ANSWER],
                wanted: true,
                journal_fails: false,
                claude: true,
                given: Given::default(),
                applies: true,
            }
        }
    }

    fn claude_of(held: bool) -> fb_workbench::MockClaudeTokens {
        let mut claude = fb_workbench::MockClaudeTokens::new();
        claude
            .expect_token()
            .returning(move |_| Ok(held.then(|| Token::new("sk-ant-oat01-ana"))));
        claude
    }

    fn executor(world: World, seen: &Shared) -> Executor {
        let mut runs = MockUnitRuns::new();
        let first = UnitRun {
            given: world.given.clone(),
            ..run("r1", "a")
        };
        let claims = Arc::new(Mutex::new(vec![run("r2", "b"), first]));
        let due = claims.clone();
        runs.expect_claim_run()
            .returning(move |_| Ok(due.lock().unwrap().pop()));
        let wanted = world.wanted;
        runs.expect_report_run().returning(move |_, _| {
            Ok(if wanted {
                Signal::Proceed
            } else {
                Signal::Stop
            })
        });
        let s = seen.clone();
        runs.expect_keep_given().returning(move |id, given| {
            s.lock().unwrap().kept.push((id.into(), given.clone()));
            Ok(())
        });
        let s = seen.clone();
        runs.expect_finish_run().returning(move |id, end| {
            let mut seen = s.lock().unwrap();
            let status = if wanted {
                end.status
            } else {
                RunStatus::Stopped
            };
            seen.ends
                .push((id.into(), status, end.error.clone(), end.meter.cost_usd));
            if !wanted {
                return Ok(None);
            }
            match &end.then {
                Then::Nothing => {}
                Then::Run(line) => {
                    seen.moved.push(line.clone());
                    return Ok(claims.lock().unwrap().pop());
                }
                Then::MoveAndWait(line, reason) => {
                    seen.moved.push(line.clone());
                    seen.states.push((UnitState::Waiting, reason.clone()));
                }
                Then::Wait(reason) => seen.states.push((UnitState::Waiting, reason.clone())),
                Then::Stall(cause) => seen.states.push((UnitState::Stalled, cause.clone())),
            }
            Ok(None)
        });

        let mut journal = MockUnitJournal::new();
        let s = seen.clone();
        let fails = world.journal_fails;
        journal
            .expect_note_unit()
            .returning(move |_, _, note, text| {
                if fails {
                    return Err(fb_storage::Error::NotFound("unit"));
                }
                s.lock().unwrap().notes.push((note, text.into()));
                Ok(None)
            });
        let mut units = MockUnitStore::new();
        units.expect_get_unit().returning(|_| Ok(Some(unit())));
        let mut factories = MockFactoryStore::new();
        let lines = world.lines;
        factories.expect_get_factory().returning(move |_| {
            Ok(Some(fb_storage::Factory {
                id: "f1".into(),
                project_id: "p1".into(),
                name: "F".into(),
                entries: vec![],
                exits: vec![],
                lines: lines.clone(),
                created_by: "ana".into(),
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            }))
        });
        let mut projects = MockProjectStore::new();
        projects.expect_get_project().returning(|_| {
            Ok(Some(Project {
                id: "p1".into(),
                name: "shop".into(),
                repository: "https://git.example.com/acme/shop.git".into(),
                created_by: "ana".into(),
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            }))
        });

        let mut sandbox = MockSandbox::new();
        let s = seen.clone();
        sandbox.expect_create().returning(move |spec| {
            assert!(spec.agent_homes.is_empty());
            assert!(spec.domains.iter().any(|d| d == "api.anthropic.com"));
            s.lock().unwrap().created += 1;
            Ok("box".into())
        });
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: true,
                output: "+dark".into(),
            })
        });
        let output = world.output;
        let s = seen.clone();
        let applies = world.applies;
        sandbox
            .expect_stream()
            .returning(move |_, command, input, env| {
                if command == APPLY {
                    s.lock().unwrap().patches.push(input.into());
                    let mut lines = MockLines::new();
                    lines.expect_next_line().returning(|| Ok(None));
                    lines.expect_finish().returning(move || {
                        Ok(Exec {
                            success: applies,
                            output: "patch does not apply".into(),
                        })
                    });
                    return Ok(Box::new(lines));
                }
                assert_eq!(
                    env,
                    [(
                        CLAUDE_TOKEN_VARIABLE.to_owned(),
                        "sk-ant-oat01-ana".to_owned()
                    )]
                );
                s.lock().unwrap().prompts.push(input.into());
                let mut lines = MockLines::new();
                let mut left: Vec<String> = output.iter().rev().map(|l| (*l).to_owned()).collect();
                lines.expect_next_line().returning(move || Ok(left.pop()));
                lines.expect_finish().returning(|| {
                    Ok(Exec {
                        success: true,
                        output: "stderr words".into(),
                    })
                });
                Ok(Box::new(lines))
            });
        let s = seen.clone();
        sandbox.expect_destroy().returning(move |_| {
            s.lock().unwrap().destroyed += 1;
            Ok(())
        });

        let mut checkout = MockCheckout::new();
        checkout.expect_checkout().returning(|_, _| {
            Ok(Checked::new(
                tempfile::tempdir().unwrap(),
                Root {
                    files: vec![],
                    package_json: None,
                    forgebox_yml: None,
                },
            ))
        });
        let mut connections = MockConnections::new();
        connections
            .expect_token()
            .returning(|_, _| Ok(Some(Token::new("gho_secret"))));

        Executor {
            runs: Arc::new(runs),
            journal: Arc::new(journal),
            units: Arc::new(units),
            factories: Arc::new(factories),
            projects: Arc::new(projects),
            sandbox: Arc::new(sandbox),
            checkout: Arc::new(checkout),
            claude: Arc::new(claude_of(world.claude)),
            connections: Arc::new(connections),
            settings: Settings {
                image: "img".into(),
                allowed_domains: vec![],
                run_limit: Duration::from_secs(60),
                report_every: Duration::from_millis(10),
                lost_after: Duration::from_secs(60),
            },
        }
    }

    async fn ran(world: World) -> Seen {
        let seen = Shared::default();
        assert!(
            executor(world, &seen)
                .run_next(&CancellationToken::new())
                .await
                .unwrap()
        );
        std::mem::take(&mut seen.lock().unwrap())
    }

    #[tokio::test]
    async fn a_run_writes_what_the_agent_does_then_waits_for_a_person() {
        let seen = ran(World::default()).await;
        assert_eq!(
            seen.notes,
            [
                (
                    Note::Prompt,
                    "Instruction of a\n\n## Request\nMake it dark".to_owned()
                ),
                (Note::Thought, "Hmm".to_owned()),
                (Note::Action, "Bash: ls".to_owned()),
                (
                    Note::Output,
                    "Changes in the working copy:\n+dark".to_owned()
                ),
            ]
        );
        assert_eq!(
            seen.ends,
            [(
                "r1".to_owned(),
                RunStatus::Succeeded,
                String::new(),
                Some(0.5)
            )]
        );
        assert_eq!(
            seen.states,
            [(UnitState::Waiting, "The last line has finished".to_owned())]
        );
        assert_eq!(
            seen.prompts,
            ["Instruction of a\n\n## Request\nMake it dark"]
        );
        assert_eq!((seen.created, seen.destroyed), (1, 1));
    }

    #[tokio::test]
    async fn a_replayed_run_starts_from_what_the_run_was_given() {
        let given = Given {
            answer: "Plan".into(),
            changes: "diff --git a/x b/x".into(),
        };
        let seen = ran(World {
            given: given.clone(),
            ..World::default()
        })
        .await;
        assert_eq!(seen.patches, ["diff --git a/x b/x"]);
        assert_eq!(
            seen.prompts,
            [
                "Instruction of a\n\n## Request\nMake it dark\n\n## Answer of the previous line\nPlan"
            ]
        );
        assert_eq!(seen.kept[0].1.answer, "Plan");
    }

    #[tokio::test]
    async fn every_run_of_a_chain_keeps_what_it_was_given() {
        let seen = ran(World {
            lines: vec![line("a", &["b"]), line("b", &[])],
            ..World::default()
        })
        .await;
        let kept: Vec<_> = seen
            .kept
            .iter()
            .map(|(id, given)| (id.as_str(), given.answer.as_str(), given.changes.as_str()))
            .collect();
        assert_eq!(kept, [("r1", "", "+dark"), ("r2", "Done", "+dark")]);
        assert!(seen.patches.is_empty());
    }

    #[tokio::test]
    async fn changes_that_no_longer_apply_stall_the_unit() {
        let seen = ran(World {
            given: Given {
                answer: String::new(),
                changes: "diff".into(),
            },
            applies: false,
            ..World::default()
        })
        .await;
        assert_eq!(
            seen.ends[0].2,
            "the changes of the previous lines no longer apply: patch does not apply"
        );
        assert!(seen.prompts.is_empty());
    }

    #[rstest]
    #[case(vec![r#"{"type":"result","is_error":true,"result":"API Error: overloaded"}"#], "API Error: overloaded")]
    #[case(
        vec![r#"{"type":"result","is_error":true,"result":"Not logged in · Please run /login"}"#],
        "Not logged in · Please run /login. Connect Claude again, then take this unit and send it again"
    )]
    #[case(vec![THINKING], "the agent ended without saying it succeeded: stderr words")]
    #[case(vec![r#"{"type":"result","is_error":true,"result":"a\u0000b"}"#], "a\u{fffd}b")]
    #[tokio::test]
    async fn a_failed_run_stalls_the_unit_with_the_cause(
        #[case] output: Vec<&'static str>,
        #[case] cause: &str,
    ) {
        let seen = ran(World {
            output,
            ..World::default()
        })
        .await;
        assert_eq!(seen.ends[0].1, RunStatus::Failed);
        assert_eq!(seen.ends[0].2, cause);
        assert_eq!(seen.states, [(UnitState::Stalled, cause.to_owned())]);
        assert_eq!(seen.destroyed, 1);
    }

    #[tokio::test]
    async fn a_run_of_a_person_without_claude_says_where_to_connect() {
        let seen = ran(World {
            claude: false,
            ..World::default()
        })
        .await;
        assert_eq!(seen.ends[0].2, NO_CLAUDE);
        assert_eq!(seen.created, 0);
    }

    #[tokio::test]
    async fn the_claude_token_is_never_recorded() {
        let seen = ran(World {
            output: vec![r#"{"type":"result","is_error":false,"result":"it is sk-ant-oat01-ana"}"#],
            ..World::default()
        })
        .await;
        assert!(
            !seen
                .notes
                .iter()
                .any(|(_, text)| text.contains("sk-ant-oat01-ana"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_paused_run_freezes_its_agent_and_the_time_does_not_count() {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        let mut runs = MockUnitRuns::new();
        let signals = Mutex::new(
            std::iter::repeat_n(Signal::Pause, 20)
                .chain([Signal::Proceed, Signal::Stop])
                .rev()
                .collect::<Vec<_>>(),
        );
        runs.expect_report_run()
            .returning(move |_, _| Ok(signals.lock().unwrap().pop().unwrap()));
        executor.runs = Arc::new(runs);
        let mut sandbox = MockSandbox::new();
        sandbox.expect_pause().times(1).returning(|_| Ok(()));
        sandbox.expect_resume().times(1).returning(|_| Ok(()));
        executor.sandbox = Arc::new(sandbox);
        executor.settings.run_limit = Duration::from_secs(60);
        executor.settings.report_every = Duration::from_secs(5);
        let (_progress, seen_progress) = watch::channel(Progress {
            sandbox_id: "box".into(),
            agent_working: true,
            ..Progress::default()
        });

        assert_eq!(executor.watch("r1", seen_progress).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_is_not_frozen_before_its_agent_works() {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        let mut runs = MockUnitRuns::new();
        let signals = Mutex::new(vec![Signal::Stop, Signal::Pause]);
        runs.expect_report_run()
            .returning(move |_, _| Ok(signals.lock().unwrap().pop().unwrap()));
        executor.runs = Arc::new(runs);
        let mut sandbox = MockSandbox::new();
        sandbox.expect_pause().never();
        executor.sandbox = Arc::new(sandbox);
        let (_progress, seen_progress) = watch::channel(Progress::default());

        assert_eq!(executor.watch("r1", seen_progress).await, None);
    }

    #[tokio::test]
    async fn the_text_given_to_the_agent_is_recorded_before_what_it_does() {
        let seen = ran(World::default()).await;
        assert_eq!(seen.notes[0], (Note::Prompt, seen.prompts[0].clone()));
    }

    #[tokio::test]
    async fn a_record_that_cannot_be_written_ends_the_run() {
        let seen = ran(World {
            journal_fails: true,
            ..World::default()
        })
        .await;
        assert_eq!(seen.ends[0].1, RunStatus::Failed);
        assert_eq!(
            seen.ends[0].2,
            "writing the journal failed: unit: not found"
        );
    }

    #[tokio::test]
    async fn the_next_line_runs_in_the_same_sandbox_with_the_previous_answer() {
        let seen = ran(World {
            lines: vec![line("a", &["b"]), line("b", &[])],
            ..World::default()
        })
        .await;
        assert_eq!(seen.moved, ["b"]);
        assert_eq!(seen.ends.len(), 2);
        assert_eq!(
            seen.prompts[1],
            "Instruction of b\n\n## Request\nMake it dark\n\n## Answer of the previous line\nDone"
        );
        assert_eq!((seen.created, seen.destroyed), (1, 1));
    }

    #[tokio::test]
    async fn a_run_no_longer_wanted_stops_and_leaves_the_unit_alone() {
        let seen = ran(World {
            wanted: false,
            ..World::default()
        })
        .await;
        assert_eq!(seen.ends[0].1, RunStatus::Stopped);
        assert!(seen.states.is_empty());
    }

    #[rstest]
    #[case(vec![line("a", &[])], Then::Wait("The last line has finished".into()))]
    #[case(vec![line("a", &["b"]), line("b", &[])], Then::Run("b".into()))]
    #[case(
        vec![line("a", &["b"]), Line::workflow("b", "Ship")],
        Then::MoveAndWait("b".into(), "The line Ship cannot run yet".into())
    )]
    #[case(
        vec![line("a", &["b", "c"]), line("b", &[]), line("c", &[])],
        Then::Wait("Several lines follow, which cannot run together yet".into())
    )]
    fn where_a_unit_goes_after_a_line(#[case] lines: Vec<Line>, #[case] expected: Then) {
        assert_eq!(after(&lines, "a"), expected);
    }

    #[rstest]
    #[case("", "(no output)")]
    #[case("ok", "ok")]
    fn a_record_text_is_never_empty(#[case] text: &str, #[case] kept: &str) {
        assert_eq!(bounded(text), kept);
    }

    #[test]
    fn a_text_over_the_limit_is_replaced_by_its_size() {
        let text = "x".repeat(MAX_RECORD_TEXT + 1);
        assert_eq!(
            bounded(&text),
            "(1000001 bytes: longer than the journal keeps)"
        );
    }

    struct Hangs;

    #[async_trait::async_trait]
    impl Checkout for Hangs {
        async fn checkout(&self, _: &str, _: &Token) -> Result<Checked, fb_workbench::Error> {
            std::future::pending().await
        }
    }

    #[rstest]
    #[case(false, Duration::from_millis(20), "the run was cut after 0 minutes")]
    #[case(true, Duration::from_secs(60), STOPPING)]
    #[tokio::test]
    async fn a_run_that_is_cut_stalls_its_unit_and_loses_its_sandbox(
        #[case] stopping: bool,
        #[case] limit: Duration,
        #[case] cause: &str,
    ) {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        executor.checkout = Arc::new(Hangs);
        executor.settings.run_limit = limit;
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if stopping {
                cancel.cancel();
            }
        });

        executor.run_next(&stop).await.unwrap();
        stopper.await.unwrap();

        let seen = seen.lock().unwrap();
        assert_eq!(seen.states, [(UnitState::Stalled, cause.to_owned())]);
        assert_eq!(seen.destroyed, 1);
    }

    #[tokio::test]
    async fn without_a_github_connection_the_run_fails_and_says_what_to_do() {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        executor.connections = Arc::new(connections);

        executor.run_next(&CancellationToken::new()).await.unwrap();

        assert_eq!(
            seen.lock().unwrap().ends[0].2,
            "no GitHub connection: connect GitHub in Settings, under GitHub"
        );
    }

    #[tokio::test]
    async fn a_failing_install_fails_the_run_with_its_output() {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        let mut checkout = MockCheckout::new();
        checkout.expect_checkout().returning(|_, _| {
            Ok(Checked::new(
                tempfile::tempdir().unwrap(),
                Root {
                    files: vec![],
                    package_json: None,
                    forgebox_yml: Some("install: make deps".into()),
                },
            ))
        });
        executor.checkout = Arc::new(checkout);
        let mut sandbox = MockSandbox::new();
        sandbox.expect_create().returning(|_| Ok("box".into()));
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_destroy().returning(|_| Ok(()));
        sandbox.expect_exec().returning(|_, command| {
            Ok(Exec {
                success: command != "make deps",
                output: "no rule".into(),
            })
        });
        executor.sandbox = Arc::new(sandbox);

        executor.run_next(&CancellationToken::new()).await.unwrap();

        assert_eq!(seen.lock().unwrap().ends[0].2, "install failed: no rule");
        assert_eq!(
            seen.lock().unwrap().notes,
            [(Note::Setup, "$ make deps\nno rule".to_owned())]
        );
    }

    #[tokio::test]
    async fn a_tool_result_is_written_as_one() {
        let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"two files"}]}}"#;
        let seen = ran(World {
            output: vec![result, ANSWER],
            ..World::default()
        })
        .await;
        assert!(
            seen.notes.contains(&(Note::Result, "two files".to_owned())),
            "{:?}",
            seen.notes
        );
    }

    #[test]
    fn a_nul_byte_never_reaches_the_journal() {
        assert_eq!(bounded("a\0b"), "a\u{fffd}b");
    }

    #[test]
    fn the_changes_hold_what_the_agent_committed_staged_and_left() {
        let dir = tempfile::tempdir().unwrap();
        let sh = |script: &str| {
            let out = std::process::Command::new("sh")
                .args(["-ec", script])
                .current_dir(dir.path())
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        sh("git init -q && echo a > a && git add a && git commit -qm a");
        sh(MARK_BASE);
        sh("echo committed > b && git add b && git commit -qm b");
        sh("echo staged > c && git add c && echo left > d");

        let changes = sh(CHANGES);

        for word in ["+committed", "+staged", "+left"] {
            assert!(changes.contains(word), "{changes}");
        }
    }

    #[tokio::test]
    async fn a_lost_run_loses_its_sandbox() {
        let seen = Shared::default();
        let mut executor = executor(World::default(), &seen);
        let mut runs = MockUnitRuns::new();
        runs.expect_lose_runs().returning(|_, error| {
            Ok(vec![UnitRun {
                sandbox_id: "box".into(),
                error: error.into(),
                ..run("r1", "a")
            }])
        });
        executor.runs = Arc::new(runs);

        executor.recover().await.unwrap();

        let seen = seen.lock().unwrap();
        assert_eq!(seen.destroyed, 1);
    }
}
