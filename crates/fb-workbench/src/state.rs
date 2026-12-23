use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::Serialize;

use crate::error::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Starting,
    Cloning,
    Installing,
    Launching,
    Ready,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Boot,
    Clone,
    Install,
    Launch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Work,
    Preview,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::Work => "work",
            Purpose::Preview => "preview",
        }
    }
}

impl FromStr for Purpose {
    type Err = Error;

    fn from_str(raw: &str) -> Result<Self, Error> {
        match raw {
            "preview" => Ok(Purpose::Preview),
            "work" => Ok(Purpose::Work),
            other => Err(Error::Backend(format!("unknown purpose {other:?}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    StepDone,
    StepFailed,
    Stop,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Cloning => "cloning",
            State::Installing => "installing",
            State::Launching => "launching",
            State::Ready => "ready",
            State::Failed => "failed",
            State::Stopped => "stopped",
        }
    }

    pub fn is_active(self) -> bool {
        !matches!(self, State::Failed | State::Stopped)
    }

    pub fn step(self) -> Option<Step> {
        match self {
            State::Starting => Some(Step::Boot),
            State::Cloning => Some(Step::Clone),
            State::Installing => Some(Step::Install),
            State::Launching => Some(Step::Launch),
            State::Ready | State::Failed | State::Stopped => None,
        }
    }
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Boot => "boot",
            Step::Clone => "clone",
            Step::Install => "install",
            Step::Launch => "launch",
        }
    }

    pub fn timeout(self) -> Duration {
        Duration::from_secs(match self {
            Step::Boot => 60,
            Step::Clone => 300,
            Step::Install => 900,
            Step::Launch => 120,
        })
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Event::StepDone => "step done",
            Event::StepFailed => "step failed",
            Event::Stop => "stop",
        })
    }
}

impl FromStr for Step {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        [Step::Boot, Step::Clone, Step::Install, Step::Launch]
            .into_iter()
            .find(|step| step.as_str() == s)
            .ok_or_else(|| Error::UnknownStep(s.to_string()))
    }
}

impl FromStr for State {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        [
            State::Starting,
            State::Cloning,
            State::Installing,
            State::Launching,
            State::Ready,
            State::Failed,
            State::Stopped,
        ]
        .into_iter()
        .find(|state| state.as_str() == s)
        .ok_or_else(|| Error::UnknownState(s.to_string()))
    }
}

pub fn next(state: State, event: Event) -> Result<State, Error> {
    let to = match (state, event) {
        (State::Starting, Event::StepDone) => State::Cloning,
        (State::Cloning, Event::StepDone) => State::Installing,
        (State::Installing, Event::StepDone) => State::Launching,
        (State::Launching, Event::StepDone) => State::Ready,
        (state, Event::StepFailed) if state.step().is_some() => State::Failed,
        (state, Event::Stop) if state.is_active() => State::Stopped,
        _ => return Err(Error::Transition { state, event }),
    };
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const ALL: [State; 7] = [
        State::Starting,
        State::Cloning,
        State::Installing,
        State::Launching,
        State::Ready,
        State::Failed,
        State::Stopped,
    ];

    #[rstest]
    #[case(State::Starting, Event::StepDone, State::Cloning)]
    #[case(State::Cloning, Event::StepDone, State::Installing)]
    #[case(State::Installing, Event::StepDone, State::Launching)]
    #[case(State::Launching, Event::StepDone, State::Ready)]
    #[case(State::Starting, Event::StepFailed, State::Failed)]
    #[case(State::Cloning, Event::StepFailed, State::Failed)]
    #[case(State::Installing, Event::StepFailed, State::Failed)]
    #[case(State::Launching, Event::StepFailed, State::Failed)]
    #[case(State::Starting, Event::Stop, State::Stopped)]
    #[case(State::Cloning, Event::Stop, State::Stopped)]
    #[case(State::Installing, Event::Stop, State::Stopped)]
    #[case(State::Launching, Event::Stop, State::Stopped)]
    #[case(State::Ready, Event::Stop, State::Stopped)]
    fn allowed_transitions(#[case] from: State, #[case] event: Event, #[case] to: State) {
        assert_eq!(next(from, event), Ok(to));
    }

    #[rstest]
    #[case(State::Ready, Event::StepDone)]
    #[case(State::Ready, Event::StepFailed)]
    #[case(State::Failed, Event::StepDone)]
    #[case(State::Failed, Event::StepFailed)]
    #[case(State::Failed, Event::Stop)]
    #[case(State::Stopped, Event::StepDone)]
    #[case(State::Stopped, Event::StepFailed)]
    #[case(State::Stopped, Event::Stop)]
    fn refused_transitions(#[case] from: State, #[case] event: Event) {
        assert_eq!(
            next(from, event),
            Err(Error::Transition { state: from, event })
        );
    }

    #[rstest]
    #[case(State::Starting, true, Some(Step::Boot))]
    #[case(State::Cloning, true, Some(Step::Clone))]
    #[case(State::Installing, true, Some(Step::Install))]
    #[case(State::Launching, true, Some(Step::Launch))]
    #[case(State::Ready, true, None)]
    #[case(State::Failed, false, None)]
    #[case(State::Stopped, false, None)]
    fn active_and_step(#[case] state: State, #[case] active: bool, #[case] step: Option<Step>) {
        assert_eq!(state.is_active(), active);
        assert_eq!(state.step(), step);
    }

    #[test]
    fn steps_parse_and_serialize_by_name() {
        for step in [Step::Boot, Step::Clone, Step::Install, Step::Launch] {
            assert_eq!(step.as_str().parse::<Step>(), Ok(step));
            assert_eq!(serde_json::to_value(step).unwrap(), step.as_str());
        }
        assert_eq!(
            "build".parse::<Step>(),
            Err(Error::UnknownStep("build".into()))
        );
    }

    #[test]
    fn states_serialize_by_name() {
        for state in ALL {
            assert_eq!(serde_json::to_value(state).unwrap(), state.as_str());
        }
    }

    #[test]
    fn names_round_trip() {
        for state in ALL {
            assert_eq!(state.as_str().parse::<State>(), Ok(state));
        }
        assert_eq!(
            "paused".parse::<State>(),
            Err(Error::UnknownState("paused".into()))
        );
    }

    #[rstest]
    #[case(Step::Boot, "boot", 60)]
    #[case(Step::Clone, "clone", 300)]
    #[case(Step::Install, "install", 900)]
    #[case(Step::Launch, "launch", 120)]
    fn step_names_and_timeouts(#[case] step: Step, #[case] name: &str, #[case] secs: u64) {
        assert_eq!(step.as_str(), name);
        assert_eq!(step.timeout(), Duration::from_secs(secs));
    }
}
