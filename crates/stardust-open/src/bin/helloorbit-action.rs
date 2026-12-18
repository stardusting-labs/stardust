#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

use stardust_open::mcp::{ClientError, is_tool_name, parse_arguments};
use stardust_open::payload::{canonical_bytes, tool_call_payload};
use stardust_open::public_output::public_projection;
use stardust_open::runtime::{self, RuntimeError};
use stardust_open::sarif::to_public_sarif;

const PREVIEW_ID: u64 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuotaPolicy {
    Fail,
    Warn,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Sarif,
}

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return fail(RuntimeError::Io(error)),
    };
    match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if quota_policy() == QuotaPolicy::Warn && is_quota(&error) {
                eprintln!(
                    "::warning::HelloOrbit plan limit reached; continuing because on-quota is warn"
                );
                return ExitCode::SUCCESS;
            }
            fail(error)
        }
    }
}

async fn run() -> Result<(), RuntimeError> {
    let command = std::env::var("HELLOORBIT_ACTION_COMMAND").unwrap_or_else(|_| "list".to_owned());
    let tool = std::env::var("HELLOORBIT_ACTION_TOOL").unwrap_or_default();
    let encoded_arguments =
        std::env::var("HELLOORBIT_ACTION_ARGUMENTS").unwrap_or_else(|_| "{}".to_owned());
    let show_payload = flag("HELLOORBIT_ACTION_SHOW_PAYLOAD")?;
    let format = match std::env::var("HELLOORBIT_ACTION_FORMAT")
        .unwrap_or_else(|_| "json".to_owned())
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => OutputFormat::Json,
        "sarif" => OutputFormat::Sarif,
        _ => {
            return Err(ClientError::InvalidToolCall("action format must be json or sarif").into());
        }
    };
    if command != "list" && command != "call" {
        return Err(ClientError::InvalidToolCall("action command must be list or call").into());
    }
    let arguments = if encoded_arguments.trim().is_empty() {
        None
    } else {
        parse_arguments(&encoded_arguments)?
    };
    if command == "call" && !is_tool_name(&tool) {
        return Err(
            ClientError::InvalidToolCall("action tool is not in the reviewed manifest").into(),
        );
    }
    if show_payload {
        let payload = if command == "list" {
            stardust_open::payload::list_tools_payload(PREVIEW_ID)
        } else {
            tool_call_payload(PREVIEW_ID, &tool, arguments)
        };
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&canonical_bytes(&payload))
            .map_err(RuntimeError::Io)?;
        writeln!(stdout).map_err(RuntimeError::Io)?;
        return Ok(());
    }
    if command == "list" {
        let result = runtime::action_list_tools().await?;
        let value = serde_json::to_value(result).map_err(|_| ClientError::Encode)?;
        print_json(public_projection(&value))?;
        return Ok(());
    }
    let result = runtime::action_call_tool(&tool, arguments).await?;
    let value = serde_json::to_value(result).map_err(|_| ClientError::Encode)?;
    match format {
        OutputFormat::Json => print_json(public_projection(&value))?,
        OutputFormat::Sarif => {
            print_json(
                to_public_sarif("helloorbit-action", &value).map_err(|_| ClientError::Encode)?,
            )?;
        }
    }
    Ok(())
}

fn flag(name: &str) -> Result<bool, ClientError> {
    match std::env::var(name) {
        Ok(value) => match value.as_str() {
            "1" | "true" | "TRUE" | "yes" | "on" => Ok(true),
            "0" | "false" | "FALSE" | "no" | "off" | "" => Ok(false),
            _ => Err(ClientError::InvalidToolCall(
                "action boolean flag must be 0 or 1",
            )),
        },
        Err(_) => Ok(false),
    }
}

fn quota_policy() -> QuotaPolicy {
    match std::env::var("HELLOORBIT_ACTION_ON_QUOTA") {
        Ok(value) if value.eq_ignore_ascii_case("warn") => QuotaPolicy::Warn,
        _ => QuotaPolicy::Fail,
    }
}

fn is_quota(error: &RuntimeError) -> bool {
    matches!(error, RuntimeError::Client(error) if error.is_quota_exceeded())
}

fn print_json(value: serde_json::Value) -> Result<(), RuntimeError> {
    let encoded = serde_json::to_vec_pretty(&value).map_err(|_| ClientError::Encode)?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&encoded).map_err(RuntimeError::Io)?;
    writeln!(stdout).map_err(RuntimeError::Io)?;
    Ok(())
}

fn fail(error: impl std::fmt::Display) -> ExitCode {
    eprintln!("{error}");
    ExitCode::FAILURE
}
