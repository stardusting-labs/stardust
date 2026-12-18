#![forbid(unsafe_code)]

use std::process::ExitCode;

use stardust_open::mcp::{self, endpoint_from_env};
use stardust_open::runtime;

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("usage: helloorbit-mcp [--url URL] [--local-only] [serve]");
        return ExitCode::SUCCESS;
    }
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("helloorbit-mcp: {message}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match runtime_builder() {
        Ok(runtime) => runtime,
        Err(error) => return fail(error),
    };
    let result = runtime.block_on(async {
        if !options.local_only && endpoint_from_env(options.url.clone()).is_some() {
            let config = runtime::remote_config(options.url)?;
            mcp::serve_stdio(config).await?;
        } else {
            mcp::serve_stdio_local().await?;
        }
        Ok::<(), runtime::RuntimeError>(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(error),
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
struct Options {
    url: Option<String>,
    local_only: bool,
}

fn parse_args(args: &[String]) -> Result<Options, &'static str> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--url" if options.url.is_none() => {
                index += 1;
                options.url = Some(args.get(index).cloned().ok_or("missing value for --url")?);
            }
            "--local-only" if !options.local_only => options.local_only = true,
            "serve" => {}
            _ => return Err("unknown command or option; use --help"),
        }
        index += 1;
    }
    Ok(options)
}

fn runtime_builder() -> Result<tokio::runtime::Runtime, runtime::RuntimeError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(runtime::RuntimeError::Io)
}

fn fail(error: impl std::fmt::Display) -> ExitCode {
    eprintln!("{error}");
    ExitCode::FAILURE
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_only_is_an_explicit_offline_mode() {
        let options = parse_args(&["--local-only".to_owned(), "serve".to_owned()]).unwrap();
        assert_eq!(
            options,
            Options {
                url: None,
                local_only: true
            }
        );
    }

    #[test]
    fn url_and_local_only_are_accepted_together() {
        let options = parse_args(&[
            "--url".to_owned(),
            "https://helloorbit.app".to_owned(),
            "--local-only".to_owned(),
        ])
        .unwrap();
        assert_eq!(options.url.as_deref(), Some("https://helloorbit.app"));
        assert!(options.local_only);
    }
}
