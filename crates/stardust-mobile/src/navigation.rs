use stardust_core::api::{is_allowed_https_url, DEFAULT_SERVER_BASE};
use url::Url;

pub const APP_URL: &str = "https://helloorbit.app/app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    Allow,
    OpenExternal,
    Deny,
}

pub fn classify(value: &str) -> Navigation {
    if is_bundled_asset(value) {
        return Navigation::Allow;
    }
    let Some(url) = browser_url(value) else {
        return Navigation::Deny;
    };
    if is_bundled_asset_origin(&url) {
        return Navigation::Deny;
    }
    if is_allowed_https_url(DEFAULT_SERVER_BASE, url.as_str()) {
        Navigation::Allow
    } else if has_untrusted_port(&url) || is_lookalike_host(&url) {
        Navigation::Deny
    } else {
        Navigation::OpenExternal
    }
}

pub fn browser_destination(value: &str) -> Option<Url> {
    let url = browser_url(value)?;
    if is_bundled_asset_origin(&url) {
        return None;
    }
    (classify(url.as_str()) != Navigation::Deny).then_some(url)
}

pub fn browser_url(value: &str) -> Option<Url> {
    if value.is_empty() || value.trim() != value || has_forbidden_characters(value) {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

fn is_bundled_asset(value: &str) -> bool {
    if value.is_empty() || value.trim() != value || has_forbidden_characters(value) {
        return false;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return false;
    }
    is_bundled_asset_origin(&url)
}

fn is_bundled_asset_origin(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "asset" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    }
}

fn has_untrusted_port(url: &Url) -> bool {
    url.port().is_some()
}

fn is_lookalike_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if host == "helloorbit.app" {
        return false;
    }

    let mut labels = host.split('.');
    let first = labels.next().unwrap_or_default();
    let brand = if first == "www" {
        labels.next().unwrap_or_default()
    } else {
        first
    };
    let normalized: String = brand
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect();
    normalized.starts_with("helloorbit")
}

fn has_forbidden_characters(value: &str) -> bool {
    value
        .chars()
        .any(|character| character.is_control() || character.is_whitespace() || character == '\\')
}

#[cfg(test)]
mod tests {
    use super::{browser_destination, browser_url, classify, Navigation, APP_URL};

    #[test]
    fn allows_helloorbit_and_bundled_assets_in_the_shell() {
        for url in [
            APP_URL,
            "https://helloorbit.app/account?user_code=ABCD-EFGH",
            "https://HelloOrbit.app:443/app",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/index.html",
            "tauri://localhost/index.html",
            "asset://localhost/icon.png",
        ] {
            assert_eq!(classify(url), Navigation::Allow, "{url}");
        }
        for url in [
            "http://user@tauri.localhost/index.html",
            "https://tauri.localhost:8443/index.html",
        ] {
            assert_eq!(classify(url), Navigation::Deny, "{url}");
        }
    }

    #[test]
    fn sends_other_web_links_to_the_system_browser() {
        for url in [
            "http://helloorbit.app/app",
            "https://account.helloorbit.app/app",
            "https://example.com/docs",
            "http://example.com",
        ] {
            assert_eq!(classify(url), Navigation::OpenExternal, "{url}");
        }
    }

    #[test]
    fn rejects_credentials_lookalikes_and_non_web_urls() {
        for url in [
            "",
            "https://user:pass@helloorbit.app/app",
            "https://user@helloorbit.app/app",
            "https://:pass@helloorbit.app/app",
            "https://helloorbit.app@evil.example/app",
            "https://evil.example\\@helloorbit.app/app",
            "https://helloorbit.app:444/app",
            "http://helloorbit.app:8080/app",
            "https://example.com:8443/docs",
            "http://example.com:8080/docs",
            "https://helloorbit.app.evil.example/app",
            "https://helloorbitapp.example/app",
            "https://hello-orbit.example/app",
            "https://www.helloorbit.app/app",
            "https://example.com/a b",
            "https://example.com/a\nb",
            " https://example.com",
            "javascript:open(1)",
            "data:text/html,hello",
            "file:///etc/passwd",
            "intent://open/#Intent;scheme=https;end",
            "//example.com/path",
        ] {
            assert_eq!(classify(url), Navigation::Deny, "{url:?}");
        }
    }

    #[test]
    fn browser_url_accepts_only_http_and_https_with_a_host() {
        assert_eq!(
            browser_url("https://example.com/path?q=1#part")
                .unwrap()
                .as_str(),
            "https://example.com/path?q=1#part"
        );
        assert!(browser_url("http://example.com").is_some());
        for url in [
            "ftp://example.com/file",
            "mailto:hello@example.com",
            "https://user:pass@example.com",
            "https://example.com/a\\b",
        ] {
            assert!(browser_url(url).is_none(), "{url}");
        }
    }

    #[test]
    fn browser_destination_rejects_shell_assets_and_lookalikes() {
        assert_eq!(
            browser_destination(APP_URL).unwrap().as_str(),
            "https://helloorbit.app/app"
        );
        assert!(browser_destination("https://example.com/docs").is_some());
        assert!(browser_destination("http://helloorbit.app/app").is_some());
        for url in [
            "https://helloorbit.app:444/app",
            "https://helloorbit.app.evil.example/app",
            "https://example.com:8443/docs",
            "https://tauri.localhost/index.html",
            "asset://localhost/icon.png",
            "file:///etc/passwd",
        ] {
            assert!(browser_destination(url).is_none(), "{url}");
        }
    }
}
