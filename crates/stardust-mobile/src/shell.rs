use tauri::{
    webview::{NewWindowResponse, WebviewWindowBuilder},
    AppHandle, Manager, WebviewUrl,
};
use tauri_plugin_opener::OpenerExt;
use url::Url;

use crate::{
    bridge::{self, BridgeRequest, BridgeResponse},
    navigation::{self, Navigation},
};

#[tauri::command]
fn mobile_bridge(app: AppHandle, request: BridgeRequest) -> BridgeResponse {
    bridge::handle(request, |url| open_external(&app, url))
}

fn open_external(app: &AppHandle, url: &str) -> bool {
    let Some(url) = navigation::browser_destination(url) else {
        return false;
    };
    app.opener().open_url(url.as_str(), None::<&str>).is_ok()
}

fn open_navigation_target(app: &AppHandle, url: &Url) {
    if navigation::classify(url.as_str()) == Navigation::OpenExternal {
        open_external(app, url.as_str());
    }
}

const MOBILE_LINK_POLICY: &str = r#"
(() => {
  const mobile = /Android|iPhone|iPad|iPod/.test(navigator.userAgent)
    || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  if (!mobile) return;
  const isTop = window.self === window.top;

  const openInTop = (value) => {
    if (!isTop || value === undefined || value === null || value === "") return false;
    try {
      const url = new URL(value, window.location.href);
      if (url.protocol !== "http:" && url.protocol !== "https:") return false;
      window.location.assign(url.href);
      return true;
    } catch {
      return false;
    }
  };

  document.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const target = event.target;
    const anchor = target instanceof Element ? target.closest("a[target]") : null;
    if (!anchor || anchor.target.toLowerCase() !== "_blank") return;
    if (!isTop || openInTop(anchor.href)) event.preventDefault();
  }, true);

  const originalOpen = window.open.bind(window);
  window.open = (url, target, features) => {
    if (!isTop) return null;
    if (openInTop(url)) return null;
    return originalOpen(url, target, features);
  };
})();
"#;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_opener::Builder::default()
                .open_js_links_on_click(false)
                .build(),
        )
        .invoke_handler(tauri::generate_handler![mobile_bridge])
        .setup(|app| {
            let navigation_app = app.handle().clone();
            let new_window_app = app.handle().clone();
            let _webview =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Stardust")
                    .initialization_script_for_all_frames(MOBILE_LINK_POLICY)
                    .on_navigation(move |url| match navigation::classify(url.as_str()) {
                        Navigation::Allow => true,
                        Navigation::OpenExternal => {
                            open_navigation_target(&navigation_app, url);
                            false
                        }
                        Navigation::Deny => false,
                    })
                    .on_new_window(move |url, _features| {
                        match navigation::classify(url.as_str()) {
                            Navigation::Allow => {
                                if let Some(webview) = new_window_app.get_webview_window("main") {
                                    let _ = webview.navigate(url);
                                }
                            }
                            Navigation::OpenExternal => {
                                open_external(&new_window_app, url.as_str());
                            }
                            Navigation::Deny => {}
                        }
                        NewWindowResponse::Deny
                    })
                    .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Stardust");
}
