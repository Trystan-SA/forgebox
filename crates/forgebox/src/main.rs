//! ForgeBox server and CLI (port of `cmd/forgebox/main.go`).
//!
//! `forgebox serve` runs the gateway (HTTP API, WebSocket, dashboard) and the
//! in-process worker; `--role` splits them (specs 14.3.1, 14.3.2).

mod cli;
mod serve;
mod workbench;

use std::process::ExitCode;

use cli::Command;

#[tokio::main]
async fn main() -> ExitCode {
    fb_telemetry::init_logging();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&args) {
        Ok(command) => command,
        Err(cli::UsageError::Unknown(name)) => {
            eprintln!("unknown command: {name}");
            println!("{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
        Err(cli::UsageError::Missing) => {
            println!("{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
        Err(cli::UsageError::Message(message)) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    match command {
        Command::Help => {
            println!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Command::Version => {
            println!(
                "forgebox {} (commit: {}, built: {})",
                fb_config::build_info::VERSION,
                fb_config::build_info::COMMIT,
                fb_config::build_info::BUILD_DATE
            );
            ExitCode::SUCCESS
        }
        Command::Status => {
            println!("TODO: query running gateway for status");
            ExitCode::SUCCESS
        }
        Command::Init => match fb_config::Config::write_default("forgebox.yaml") {
            Ok(()) => {
                println!(
                    "Created forgebox.yaml \u{2014} edit it to configure providers and channels."
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to write config");
                ExitCode::FAILURE
            }
        },
        Command::Serve { config, role } => finish(serve::serve(&config, role).await),
        Command::Run {
            config,
            prompt,
            provider,
            model,
        } => finish(serve::run_once(&config, &prompt, provider, model).await),
    }
}

/// Logs the failure (the process log is the only error channel, as in Go).
fn finish(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %format!("{err:#}"), "forgebox failed");
            ExitCode::FAILURE
        }
    }
}
