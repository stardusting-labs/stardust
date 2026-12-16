use serde::{Deserialize, Serialize};

use crate::navigation::{self, APP_URL};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum BridgeRequest {
    ShellInfo,
    OpenExternalLink { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeResponse {
    ShellInfo {
        app_name: String,
        app_version: String,
        platform: String,
        app_url: String,
    },
    ExternalLinkOpened,
    Error {
        code: BridgeErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeErrorCode {
    InvalidUrl,
    OpenFailed,
}

pub fn handle<F>(request: BridgeRequest, open_external: F) -> BridgeResponse
where
    F: FnOnce(&str) -> bool,
{
    match request {
        BridgeRequest::ShellInfo => BridgeResponse::ShellInfo {
            app_name: "Stardust".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: std::env::consts::OS.to_string(),
            app_url: APP_URL.to_string(),
        },
        BridgeRequest::OpenExternalLink { url } => {
            let Some(url) = navigation::browser_destination(&url) else {
                return BridgeResponse::Error {
                    code: BridgeErrorCode::InvalidUrl,
                    message: "Use a safe HTTP or HTTPS link without a user name or password."
                        .to_string(),
                };
            };
            if open_external(url.as_str()) {
                BridgeResponse::ExternalLinkOpened
            } else {
                BridgeResponse::Error {
                    code: BridgeErrorCode::OpenFailed,
                    message: "The system browser did not open this link.".to_string(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{handle, BridgeErrorCode, BridgeRequest, BridgeResponse};

    #[test]
    fn bridge_request_has_two_typed_operations() {
        let info: BridgeRequest = serde_json::from_str(r#"{"type":"shell_info"}"#).unwrap();
        assert_eq!(info, BridgeRequest::ShellInfo);

        let link: BridgeRequest = serde_json::from_str(
            r#"{"type":"open_external_link","data":{"url":"https://example.com/docs"}}"#,
        )
        .unwrap();
        assert_eq!(
            link,
            BridgeRequest::OpenExternalLink {
                url: "https://example.com/docs".to_string(),
            }
        );
        assert!(
            serde_json::from_str::<BridgeRequest>(r#"{"type":"shell_info","token":"secret"}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<BridgeRequest>(
            r#"{"type":"open_external_link","data":{"url":"https://example.com"},"token":"secret"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<BridgeRequest>(
            r#"{"type":"open_external_link","data":{"url":"https://example.com","token":"secret"}}"#
        )
        .is_err());
    }

    #[test]
    fn shell_info_describes_the_app_without_a_token_operation() {
        let response = handle(BridgeRequest::ShellInfo, |_| false);
        let BridgeResponse::ShellInfo {
            app_name,
            app_version,
            app_url,
            ..
        } = response
        else {
            panic!("expected shell information");
        };
        assert_eq!(app_name, "Stardust");
        assert_eq!(app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(app_url, "https://helloorbit.app/app");
    }

    #[test]
    fn external_link_request_passes_only_a_safe_normalized_url() {
        let mut opened = None;
        let response = handle(
            BridgeRequest::OpenExternalLink {
                url: "https://example.com/docs".to_string(),
            },
            |url| {
                opened = Some(url.to_string());
                true
            },
        );
        assert_eq!(response, BridgeResponse::ExternalLinkOpened);
        assert_eq!(opened.as_deref(), Some("https://example.com/docs"));
    }

    #[test]
    fn invalid_external_link_never_reaches_the_opener() {
        let mut called = false;
        let response = handle(
            BridgeRequest::OpenExternalLink {
                url: "file:///etc/passwd".to_string(),
            },
            |_| {
                called = true;
                true
            },
        );
        assert!(!called);
        assert_eq!(
            response,
            BridgeResponse::Error {
                code: BridgeErrorCode::InvalidUrl,
                message: "Use a safe HTTP or HTTPS link without a user name or password."
                    .to_string(),
            }
        );
    }

    #[test]
    fn lookalike_external_link_never_reaches_the_opener() {
        let mut called = false;
        let response = handle(
            BridgeRequest::OpenExternalLink {
                url: "https://helloorbit.app.evil.example/app".to_string(),
            },
            |_| {
                called = true;
                true
            },
        );
        assert!(!called);
        assert_eq!(
            response,
            BridgeResponse::Error {
                code: BridgeErrorCode::InvalidUrl,
                message: "Use a safe HTTP or HTTPS link without a user name or password."
                    .to_string(),
            }
        );
    }

    #[test]
    fn opener_failure_uses_a_generic_error() {
        let response = handle(
            BridgeRequest::OpenExternalLink {
                url: "https://example.com".to_string(),
            },
            |_| false,
        );
        assert_eq!(
            response,
            BridgeResponse::Error {
                code: BridgeErrorCode::OpenFailed,
                message: "The system browser did not open this link.".to_string(),
            }
        );
    }
}
