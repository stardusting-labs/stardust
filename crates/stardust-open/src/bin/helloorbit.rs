#![forbid(unsafe_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Map, Value};
use stardust_open::auth::AuthMode;
use stardust_open::mcp::{
    ClientError, MAX_ARGUMENTS_BYTES, endpoint_from_env, is_tool_name, parse_arguments,
};
use stardust_open::payload::{canonical_bytes, tool_call_payload};
use stardust_open::public_output::public_projection;
use stardust_open::registration::{ClientId, Registration, register};
use stardust_open::runtime::{self, RuntimeError};
use stardust_open::sarif::to_sarif;

const USAGE: &str = "usage:\n  helloorbit login\n  helloorbit logout\n  helloorbit [--url URL] tools [--public]\n  helloorbit [--url URL] call --tool NAME [--arguments JSON | --arguments-file FILE] [--show-payload] [--public | --sarif]\n  helloorbit register --client claude-code|codex|cursor|orca [--command PATH] [--url URL] [--auth-required 0|1] --yes";
const PREVIEW_ID: u64 = 2;

enum Command {
    Login,
    Logout,
    Tools {
        url: Option<String>,
        public: bool,
    },
    Call {
        url: Option<String>,
        name: String,
        arguments: Option<Map<String, Value>>,
        show_payload: bool,
        public: bool,
        sarif: bool,
    },
    Register {
        client: ClientId,
        command: Option<PathBuf>,
        url: Option<String>,
        auth_required: Option<bool>,
        consent: bool,
    },
}

fn main() -> ExitCode {
    let command = match parse_command() {
        Ok(Some(command)) => command,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => return fail(error),
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return fail(RuntimeError::Io(error)),
    };
    match runtime.block_on(run(command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(error),
    }
}

async fn run(command: Command) -> Result<(), RuntimeError> {
    match command {
        Command::Login => runtime::login().await?,
        Command::Logout => runtime::logout()?,
        Command::Tools { url, public } => {
            let result = runtime::list_tools(url).await?;
            let value = serde_json::to_value(result).map_err(|_| ClientError::Encode)?;
            print_json(if public {
                public_projection(&value)
            } else {
                value
            })?;
        }
        Command::Call {
            url,
            name,
            arguments,
            show_payload,
            public,
            sarif,
        } => {
            if show_payload {
                let payload = tool_call_payload(PREVIEW_ID, &name, arguments);
                std::io::stdout()
                    .lock()
                    .write_all(&canonical_bytes(&payload))
                    .map_err(RuntimeError::Io)?;
                return Ok(());
            }
            let result = runtime::call_tool(url, &name, arguments).await?;
            let value = serde_json::to_value(result).map_err(|_| ClientError::Encode)?;
            if sarif {
                print_json(to_sarif("helloorbit-cli", &value).map_err(|_| ClientError::Encode)?)?;
            } else if public {
                print_json(public_projection(&value))?;
            } else {
                print_json(value)?;
            }
        }
        Command::Register {
            client,
            command,
            url,
            auth_required,
            consent,
        } => {
            let command = match command {
                Some(command) => command,
                None => {
                    let executable = std::env::current_exe().map_err(RuntimeError::Io)?;
                    let sibling = format!("helloorbit-mcp{}", std::env::consts::EXE_SUFFIX);
                    executable.with_file_name(sibling)
                }
            };
            let url = endpoint_from_env(url).ok_or(ClientError::Configuration(
                "set HELLOORBIT_MCP_URL or pass --url",
            ))?;
            let auth_required =
                auth_required.unwrap_or_else(|| AuthMode::from_env() == AuthMode::Required);
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or(ClientError::Configuration("HOME is not set"))?;
            let request = Registration {
                command,
                args: vec!["serve".to_owned()],
                url,
                auth_required,
            };
            let written = register(client, &home, &request, consent)?;
            if client == ClientId::Orca {
                println!("Registered HelloOrbit MCP for orca with `orca bot tools add`");
            } else {
                println!(
                    "Registered HelloOrbit MCP for {} at {}",
                    written.client.as_str(),
                    written.path.display()
                );
            }
        }
    }
    Ok(())
}

fn print_json(value: Value) -> Result<(), RuntimeError> {
    let encoded = serde_json::to_vec_pretty(&value).map_err(|_| ClientError::Encode)?;
    std::io::stdout()
        .lock()
        .write_all(&encoded)
        .map_err(RuntimeError::Io)?;
    println!();
    Ok(())
}

fn parse_command() -> Result<Option<Command>, RuntimeError> {
    let mut args = std::env::args().skip(1).peekable();
    let mut url = None;
    while args.peek().is_some_and(|arg| arg == "--url") {
        args.next();
        url = Some(
            args.next()
                .ok_or(ClientError::Configuration("missing value for --url"))?,
        );
    }
    let Some(command) = args.next() else {
        return Err(ClientError::Configuration("missing command; use --help").into());
    };
    if matches!(command.as_str(), "-h" | "--help" | "help") {
        return Ok(None);
    }
    match command.as_str() {
        "login" => {
            if args.next().is_some() {
                return Err(ClientError::InvalidToolCall("unknown login option").into());
            }
            Ok(Some(Command::Login))
        }
        "logout" => Ok(Some(Command::Logout)),
        "tools" => {
            let mut public = false;
            for argument in args.by_ref() {
                match argument.as_str() {
                    "--public" => public = true,
                    _ => return Err(ClientError::InvalidToolCall("unknown tools option").into()),
                }
            }
            Ok(Some(Command::Tools { url, public }))
        }
        "call" => parse_call(url, &mut args),
        "register" => parse_register(url, &mut args),
        _ => Err(ClientError::InvalidToolCall("unknown command; use --help").into()),
    }
}

fn parse_call(
    url: Option<String>,
    args: &mut impl Iterator<Item = String>,
) -> Result<Option<Command>, RuntimeError> {
    let mut name = None;
    let mut encoded_arguments = None;
    let mut show_payload = false;
    let mut public = false;
    let mut sarif = false;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--tool" | "--name" if name.is_none() => {
                name = Some(
                    args.next()
                        .ok_or(ClientError::InvalidToolCall("missing value for --tool"))?,
                );
            }
            "--arguments" if encoded_arguments.is_none() => {
                encoded_arguments = Some(args.next().ok_or(ClientError::InvalidToolCall(
                    "missing value for --arguments",
                ))?);
            }
            "--arguments-file" if encoded_arguments.is_none() => {
                let path = args.next().ok_or(ClientError::InvalidToolCall(
                    "missing value for --arguments-file",
                ))?;
                encoded_arguments = Some(read_arguments(Path::new(&path))?);
            }
            "--show-payload" => show_payload = true,
            "--public" if !sarif => public = true,
            "--sarif" if !public => sarif = true,
            _ => return Err(ClientError::InvalidToolCall("unknown call option").into()),
        }
    }
    let name = name.ok_or(ClientError::InvalidToolCall("call requires --tool"))?;
    if !is_tool_name(&name) {
        return Err(ClientError::InvalidToolCall(
            "tool is not in the reviewed HelloOrbit manifest",
        )
        .into());
    }
    let arguments = encoded_arguments
        .as_deref()
        .map(parse_arguments)
        .transpose()?
        .flatten();
    Ok(Some(Command::Call {
        url,
        name,
        arguments,
        show_payload,
        public,
        sarif,
    }))
}

fn parse_register(
    url: Option<String>,
    args: &mut impl Iterator<Item = String>,
) -> Result<Option<Command>, RuntimeError> {
    let mut client = None;
    let mut command = None;
    let mut url = url;
    let mut auth_required = None;
    let mut consent = false;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--client" if client.is_none() => {
                client =
                    Some(ClientId::parse(&args.next().ok_or(
                        ClientError::InvalidToolCall("missing value for --client"),
                    )?)?);
            }
            "--command" if command.is_none() => {
                command = Some(PathBuf::from(
                    args.next()
                        .ok_or(ClientError::InvalidToolCall("missing value for --command"))?,
                ));
            }
            "--url" if url.is_none() => {
                url = Some(
                    args.next()
                        .ok_or(ClientError::InvalidToolCall("missing value for --url"))?,
                );
            }
            "--auth-required" if auth_required.is_none() => {
                auth_required = Some(parse_flag(&args.next().ok_or(
                    ClientError::InvalidToolCall("missing value for --auth-required"),
                )?)?);
            }
            "--yes" | "--consent" => consent = true,
            _ => return Err(ClientError::InvalidToolCall("unknown register option").into()),
        }
    }
    let client = client.ok_or(ClientError::InvalidToolCall("register requires --client"))?;
    Ok(Some(Command::Register {
        client,
        command,
        url,
        auth_required,
        consent,
    }))
}

fn parse_flag(value: &str) -> Result<bool, ClientError> {
    match value {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(ClientError::InvalidToolCall("flag must be 0 or 1")),
    }
}

fn read_arguments(path: &Path) -> Result<String, ClientError> {
    let metadata = std::fs::metadata(path)
        .map_err(|_| ClientError::InvalidToolCall("cannot read the arguments file"))?;
    if !metadata.is_file() || metadata.len() > MAX_ARGUMENTS_BYTES as u64 {
        return Err(ClientError::InvalidToolCall(
            "arguments file must be a regular file of at most 8 KiB",
        ));
    }
    std::fs::read_to_string(path)
        .map_err(|_| ClientError::InvalidToolCall("cannot read the arguments file"))
}

fn fail(error: impl std::fmt::Display) -> ExitCode {
    eprintln!("{error}");
    ExitCode::FAILURE
}
