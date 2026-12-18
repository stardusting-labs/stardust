use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value, json};
use thiserror::Error;

const ENTRY_NAME: &str = "helloorbit";
const MAX_URL_BYTES: usize = 2048;
const MAX_ARGUMENT_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientId {
    ClaudeCode,
    Codex,
    Cursor,
    Orca,
}

impl ClientId {
    pub fn parse(value: &str) -> Result<Self, RegistrationError> {
        match value.to_ascii_lowercase().as_str() {
            "claude" | "claude-code" | "claude_code" => Ok(Self::ClaudeCode),
            "codex" => Ok(Self::Codex),
            "cursor" => Ok(Self::Cursor),
            "orca" => Ok(Self::Orca),
            _ => Err(RegistrationError::InvalidClient),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Orca => "orca",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub command: PathBuf,
    pub args: Vec<String>,
    pub url: String,
    pub auth_required: bool,
}

#[derive(Debug, Clone)]
pub struct WrittenRegistration {
    pub client: ClientId,
    pub path: PathBuf,
}

#[derive(Debug, Error)]
pub enum RegistrationError {
    #[error("registration needs explicit consent")]
    ConsentRequired,
    #[error("unknown registration client")]
    InvalidClient,
    #[error("registration command must be an absolute file path")]
    InvalidCommand,
    #[error("registration URL must be an HTTPS URL without credentials, query, or fragment")]
    InvalidUrl,
    #[error("registration arguments are invalid")]
    InvalidArguments,
    #[error("registration file is not valid JSON")]
    InvalidJson,
    #[error("registration file is a link or a directory")]
    UnsafePath,
    #[error("could not update the registration file")]
    Io,
    #[error("the Orca CLI is not available")]
    OrcaUnavailable,
    #[error("Orca could not add the HelloOrbit MCP server")]
    OrcaFailed,
}

pub fn register(
    client: ClientId,
    home: &Path,
    request: &Registration,
    consent: bool,
) -> Result<WrittenRegistration, RegistrationError> {
    if !consent {
        return Err(RegistrationError::ConsentRequired);
    }
    validate_request(request)?;
    if !home.is_dir() {
        return Err(RegistrationError::Io);
    }
    let path = match client {
        ClientId::ClaudeCode => home.join(".claude.json"),
        ClientId::Codex => home.join(".codex/config.toml"),
        ClientId::Cursor => home.join(".cursor/mcp.json"),
        ClientId::Orca => home.join(".orca"),
    };
    match client {
        ClientId::ClaudeCode | ClientId::Cursor => write_json_registration(&path, request)?,
        ClientId::Codex => write_codex_registration(&path, request)?,
        ClientId::Orca => add_orca_tool(request)?,
    }
    Ok(WrittenRegistration { client, path })
}

fn validate_request(request: &Registration) -> Result<(), RegistrationError> {
    if !request.command.is_absolute() || request.command.as_os_str().is_empty() {
        return Err(RegistrationError::InvalidCommand);
    }
    if request
        .command
        .to_string_lossy()
        .chars()
        .any(char::is_control)
    {
        return Err(RegistrationError::InvalidCommand);
    }
    if request.url.is_empty()
        || request.url.len() > MAX_URL_BYTES
        || request
            .url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(RegistrationError::InvalidUrl);
    }
    let url = url::Url::parse(&request.url).map_err(|_| RegistrationError::InvalidUrl)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(RegistrationError::InvalidUrl);
    }
    match url.scheme() {
        "https" => {}
        "http" if url.host_str().is_some_and(|host| host == "localhost") => {}
        _ => return Err(RegistrationError::InvalidUrl),
    }
    if request.args.len() > 32
        || request.args.iter().any(|argument| {
            argument.len() > MAX_ARGUMENT_BYTES || argument.chars().any(char::is_control)
        })
    {
        return Err(RegistrationError::InvalidArguments);
    }
    Ok(())
}

fn write_json_registration(path: &Path, request: &Registration) -> Result<(), RegistrationError> {
    let mut root = read_json(path)?;
    let object = root.as_object_mut().ok_or(RegistrationError::InvalidJson)?;
    let servers = object
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(RegistrationError::InvalidJson)?;
    servers.insert(ENTRY_NAME.to_owned(), json_entry(request));
    let encoded = serde_json::to_vec_pretty(&root).map_err(|_| RegistrationError::InvalidJson)?;
    atomic_write(path, &encoded)
}

fn json_entry(request: &Registration) -> Value {
    let mut env = Map::new();
    env.insert(
        "HELLOORBIT_AUTH_REQUIRED".to_owned(),
        Value::String(if request.auth_required { "1" } else { "0" }.to_owned()),
    );
    env.insert(
        "HELLOORBIT_MCP_URL".to_owned(),
        Value::String(request.url.clone()),
    );
    json!({
        "command": request.command,
        "args": request.args,
        "env": Value::Object(env),
    })
}

fn add_orca_tool(request: &Registration) -> Result<(), RegistrationError> {
    let executable = std::env::var_os("ORCA_CLI_COMMAND").unwrap_or_else(|| OsString::from("orca"));
    let status = Command::new(executable)
        .args(orca_tool_add_arguments(request))
        .status()
        .map_err(|_| RegistrationError::OrcaUnavailable)?;
    if status.success() {
        Ok(())
    } else {
        Err(RegistrationError::OrcaFailed)
    }
}

fn orca_tool_add_arguments(request: &Registration) -> Vec<String> {
    let mut parts = Vec::new();
    if request.auth_required {
        parts.push("env".to_owned());
        parts.push("HELLOORBIT_AUTH_REQUIRED=1".to_owned());
        parts.push(format!("HELLOORBIT_MCP_URL={}", shell_quote(&request.url)));
    }
    parts.push(shell_quote(&request.command.to_string_lossy()));
    parts.extend(request.args.iter().map(|argument| shell_quote(argument)));
    vec![
        "bot".to_owned(),
        "tools".to_owned(),
        "add".to_owned(),
        parts.join(" "),
        "--name".to_owned(),
        ENTRY_NAME.to_owned(),
    ]
}

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'.' | b'-' | b':' | b'=')
        })
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn read_json(path: &Path) -> Result<Value, RegistrationError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Value::Object(Map::new()));
        }
        Err(_) => return Err(RegistrationError::Io),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(RegistrationError::UnsafePath);
        }
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|_| RegistrationError::Io)?;
    if bytes.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_slice(&bytes).map_err(|_| RegistrationError::InvalidJson)
}

fn write_codex_registration(path: &Path, request: &Registration) -> Result<(), RegistrationError> {
    let existing = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err(RegistrationError::Io),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(RegistrationError::UnsafePath);
        }
        Ok(_) => fs::read_to_string(path).map_err(|_| RegistrationError::Io)?,
    };
    let mut content = remove_codex_entry(&existing);
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&format!(
        "[mcp_servers.{ENTRY_NAME}]\ncommand = \"{}\"\nargs = [{}]\nenv = {{ HELLOORBIT_AUTH_REQUIRED = \"{}\", HELLOORBIT_MCP_URL = \"{}\" }}\n",
        toml_escape(&request.command.to_string_lossy()),
        request
            .args
            .iter()
            .map(|argument| format!("\"{}\"", toml_escape(argument)))
            .collect::<Vec<_>>()
            .join(", "),
        if request.auth_required { "1" } else { "0" },
        toml_escape(&request.url),
    ));
    atomic_write(path, content.as_bytes())
}

fn remove_codex_entry(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut skipping = false;
    for line in content.lines() {
        let header = format!("[mcp_servers.{ENTRY_NAME}]");
        if line.trim() == header {
            skipping = true;
            continue;
        }
        if skipping && line.trim_start().starts_with('[') {
            skipping = false;
        }
        if !skipping {
            output.push_str(line);
            output.push('\n');
        }
    }
    output
}

fn toml_escape(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| match character {
            '\\' => "\\\\".chars().collect::<Vec<_>>(),
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\n' => "\\n".chars().collect::<Vec<_>>(),
            '\r' => "\\r".chars().collect::<Vec<_>>(),
            '\t' => "\\t".chars().collect::<Vec<_>>(),
            character => vec![character],
        })
        .collect()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), RegistrationError> {
    let parent = path.parent().ok_or(RegistrationError::Io)?;
    fs::create_dir_all(parent).map_err(|_| RegistrationError::Io)?;
    let metadata = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(RegistrationError::Io),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(RegistrationError::UnsafePath);
        }
        Ok(metadata) => Some(metadata),
    };
    let temporary_directory = tempfile::Builder::new()
        .prefix(".helloorbit-write-")
        .tempdir_in(parent)
        .map_err(|_| RegistrationError::Io)?;
    let mut temporary = tempfile::Builder::new()
        .prefix("config-")
        .suffix(".tmp")
        .tempfile_in(temporary_directory.path())
        .map_err(|_| RegistrationError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mode = metadata
            .as_ref()
            .map_or(0o600, |metadata| metadata.permissions().mode() & 0o777);
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|_| RegistrationError::Io)?;
        if temporary
            .as_file()
            .metadata()
            .map_err(|_| RegistrationError::Io)?
            .nlink()
            != 1
        {
            return Err(RegistrationError::UnsafePath);
        }
    }
    #[cfg(not(unix))]
    let _ = metadata;
    temporary
        .as_file_mut()
        .write_all(bytes)
        .map_err(|_| RegistrationError::Io)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| RegistrationError::Io)?;
    temporary.persist(path).map_err(|_| RegistrationError::Io)?;
    temporary_directory
        .close()
        .map_err(|_| RegistrationError::Io)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn request(auth_required: bool) -> Registration {
        Registration {
            command: PathBuf::from("/usr/local/bin/helloorbit-mcp"),
            args: vec!["serve".to_owned()],
            url: "https://helloorbit.app/api/pqc/v1/stardust/free/mcp".to_owned(),
            auth_required,
        }
    }

    #[test]
    fn parses_orca_as_a_registration_target() {
        assert_eq!(ClientId::parse("orca").unwrap(), ClientId::Orca);
        assert_eq!(ClientId::Orca.as_str(), "orca");
    }

    #[test]
    fn orca_wraps_remote_configuration_in_the_local_proxy() {
        assert_eq!(
            orca_tool_add_arguments(&request(true)),
            [
                "bot",
                "tools",
                "add",
                "env HELLOORBIT_AUTH_REQUIRED=1 HELLOORBIT_MCP_URL=https://helloorbit.app/api/pqc/v1/stardust/free/mcp /usr/local/bin/helloorbit-mcp serve",
                "--name",
                "helloorbit",
            ]
        );
    }

    #[test]
    fn orca_uses_a_quoted_start_command_for_local_tools() {
        let mut local = request(false);
        local.command = PathBuf::from("/opt/Hello Orbit/helloorbit-mcp");
        assert_eq!(
            orca_tool_add_arguments(&local),
            [
                "bot",
                "tools",
                "add",
                "'/opt/Hello Orbit/helloorbit-mcp' serve",
                "--name",
                "helloorbit",
            ]
        );
    }
}
