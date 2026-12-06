use std::env::VarError;

pub const USAGE: &str = "ForgeBox \u{2014} Secure AI automation for every team

Usage:
  forgebox <command> [flags]

Commands:
  serve       Start the gateway server (--config PATH, --role all|gateway|worker)
  run         Run a one-shot task (run <prompt> [--provider NAME] [--model NAME] [--config PATH])
  init        Create a default configuration file
  status      Show gateway status
  version     Print version information
  help        Show this help

Run 'forgebox <command> --help' for more information on a command.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    All,
    Gateway,
    Worker,
}

impl Role {
    pub fn runs_gateway(self) -> bool {
        matches!(self, Self::All | Self::Gateway)
    }

    pub fn runs_worker(self) -> bool {
        matches!(self, Self::All | Self::Worker)
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "all" => Some(Self::All),
            "gateway" => Some(Self::Gateway),
            "worker" => Some(Self::Worker),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Serve {
        config: String,
        role: Role,
    },
    Run {
        config: String,
        prompt: String,
        provider: Option<String>,
        model: Option<String>,
    },
    Init,
    Status,
    Version,
    Help,
}

#[derive(Debug, PartialEq, Eq)]
pub enum UsageError {
    Missing,
    Unknown(String),
    Message(String),
}

const CONFIG_VARIABLE: &str = "FORGEBOX_CONFIG";

fn default_config(
    flag: Option<String>,
    env: Result<String, VarError>,
) -> Result<String, UsageError> {
    if let Some(path) = flag {
        return Ok(path);
    }
    match env {
        Ok(path) if !path.is_empty() => Ok(path),
        Ok(_) | Err(VarError::NotPresent) => Ok("forgebox.yaml".to_owned()),
        Err(VarError::NotUnicode(_)) => Err(UsageError::Message(format!(
            "{CONFIG_VARIABLE} is not valid UTF-8; set it to the path of the config file or pass --config"
        ))),
    }
}

pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    parse_with_env(args, std::env::var(CONFIG_VARIABLE))
}

fn parse_with_env(
    args: &[String],
    env_config: Result<String, VarError>,
) -> Result<Command, UsageError> {
    let Some(name) = args.first() else {
        return Err(UsageError::Missing);
    };
    let rest = &args[1..];
    match name.as_str() {
        "serve" => {
            let mut config = None;
            let mut role = Role::All;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                let (flag, inline) = split_flag(arg);
                match flag {
                    "--config" => config = Some(value(flag, inline, &mut iter)?),
                    "--role" => {
                        let raw = value(flag, inline, &mut iter)?;
                        role = Role::parse(&raw).ok_or_else(|| {
                            UsageError::Message(format!(
                                "invalid --role {raw:?}: want all, gateway or worker"
                            ))
                        })?;
                    }
                    "-h" | "--help" => return Ok(Command::Help),
                    other => {
                        return Err(UsageError::Message(format!(
                            "unknown flag for serve: {other}"
                        )));
                    }
                }
            }
            Ok(Command::Serve {
                config: default_config(config, env_config)?,
                role,
            })
        }
        "run" => {
            let mut prompt = None;
            let (mut config, mut provider, mut model) = (None, None, None);
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                let (flag, inline) = split_flag(arg);
                match flag {
                    "--config" => config = Some(value(flag, inline, &mut iter)?),
                    "--provider" => provider = Some(value(flag, inline, &mut iter)?),
                    "--model" => model = Some(value(flag, inline, &mut iter)?),
                    "-h" | "--help" => return Ok(Command::Help),
                    _ if prompt.is_none() && !arg.starts_with("--") => prompt = Some(arg.clone()),
                    other => {
                        return Err(UsageError::Message(format!(
                            "unknown flag for run: {other}"
                        )));
                    }
                }
            }
            let prompt = prompt.ok_or_else(|| {
                UsageError::Message(
                    "usage: forgebox run <prompt> [--provider NAME] [--model NAME]".to_owned(),
                )
            })?;
            Ok(Command::Run {
                config: default_config(config, env_config)?,
                prompt,
                provider,
                model,
            })
        }
        "init" => Ok(Command::Init),
        "status" => Ok(Command::Status),
        "version" => Ok(Command::Version),
        "help" | "-h" | "--help" => Ok(Command::Help),
        other => Err(UsageError::Unknown(other.to_owned())),
    }
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
        _ => (arg, None),
    }
}

fn value<'a>(
    flag: &str,
    inline: Option<&str>,
    iter: &mut impl Iterator<Item = &'a String>,
) -> Result<String, UsageError> {
    match inline {
        Some(v) => Ok(v.to_owned()),
        None => iter
            .next()
            .cloned()
            .ok_or_else(|| UsageError::Message(format!("flag {flag} needs a value"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_commands() {
        let cases = [
            (vec!["version"], Ok(Command::Version)),
            (vec!["help"], Ok(Command::Help)),
            (vec!["--help"], Ok(Command::Help)),
            (vec!["init"], Ok(Command::Init)),
            (vec!["status"], Ok(Command::Status)),
            (vec![], Err(UsageError::Missing)),
            (vec!["nope"], Err(UsageError::Unknown("nope".into()))),
            (
                vec!["serve"],
                Ok(Command::Serve {
                    config: "forgebox.yaml".into(),
                    role: Role::All,
                }),
            ),
            (
                vec!["serve", "--config", "a.yaml", "--role=worker"],
                Ok(Command::Serve {
                    config: "a.yaml".into(),
                    role: Role::Worker,
                }),
            ),
            (
                vec!["run", "do it", "--provider", "p", "--model=m"],
                Ok(Command::Run {
                    config: "forgebox.yaml".into(),
                    prompt: "do it".into(),
                    provider: Some("p".into()),
                    model: Some("m".into()),
                }),
            ),
        ];
        for (input, want) in cases {
            assert_eq!(
                parse_with_env(&args(&input), Err(VarError::NotPresent)),
                want,
                "{input:?}"
            );
        }
    }

    #[test]
    fn rejects_bad_flags() {
        for input in [
            vec!["serve", "--role", "boss"],
            vec!["serve", "--role"],
            vec!["serve", "--bogus"],
            vec!["run"],
            vec!["run", "--provider", "p"],
        ] {
            assert!(
                matches!(
                    parse_with_env(&args(&input), Err(VarError::NotPresent)),
                    Err(UsageError::Message(_))
                ),
                "{input:?}"
            );
        }
    }

    #[test]
    fn config_precedence_is_flag_then_env_then_default() {
        let serve = |list: &[&str], env: Option<&str>| match parse_with_env(
            &args(list),
            env.map(str::to_owned).ok_or(VarError::NotPresent),
        ) {
            Ok(Command::Serve { config, .. }) => config,
            other => panic!("{other:?}"),
        };
        assert_eq!(serve(&["serve"], None), "forgebox.yaml");
        assert_eq!(serve(&["serve"], Some("")), "forgebox.yaml");
        assert_eq!(serve(&["serve"], Some("env.yaml")), "env.yaml");
        assert_eq!(
            serve(&["serve", "--config", "f.yaml"], Some("env.yaml")),
            "f.yaml"
        );
    }

    #[test]
    fn a_config_variable_that_is_not_unicode_is_refused_only_when_it_is_needed() {
        let refused = || {
            Err(UsageError::Message(
                "FORGEBOX_CONFIG is not valid UTF-8; set it to the path of the config file or pass --config"
                    .to_owned(),
            ))
        };
        let cases = [
            (vec!["serve"], refused()),
            (vec!["run", "do it"], refused()),
            (
                vec!["serve", "--config", "f.yaml"],
                Ok(Command::Serve {
                    config: "f.yaml".into(),
                    role: Role::All,
                }),
            ),
            (vec!["version"], Ok(Command::Version)),
        ];
        for (input, want) in cases {
            let unreadable = Err(VarError::NotUnicode("x".into()));
            assert_eq!(parse_with_env(&args(&input), unreadable), want, "{input:?}");
        }
    }

    #[test]
    fn role_flags() {
        assert!(Role::All.runs_gateway() && Role::All.runs_worker());
        assert!(Role::Gateway.runs_gateway() && !Role::Gateway.runs_worker());
        assert!(!Role::Worker.runs_gateway() && Role::Worker.runs_worker());
    }
}
