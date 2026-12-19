# Mobile shell decision record

Date: 2026-12-16
Status: accepted for the first runnable shell
Scope: Stardust mobile assistant, `feat/mobile-shell`

## Decision

Use **Tauri 2 with the operating-system web view** for the first iOS and Android shell. The window loads `https://helloorbit.app/app`. Keep one product engine: HelloOrbit. Do not add a second web framework, a Node application, or a copied assistant.

This replaces the older roadmap suggestion of separate SwiftUI and Kotlin screens for the first mobile shell. The owner's current choice is a hybrid web-view app. Native code still owns navigation, external links, permissions, push registration, and secret storage.

## Options compared

The sources were read on 2026-12-16 through Context7. They are the current official Tauri, Tauri plugin, Capacitor, and Capacitor plugin documentation.

| Requirement | Tauri 2 | Capacitor |
|---|---|---|
| Fit this Rust repository | The shell is a Rust crate and can use `stardust-core` directly. Tauri's mobile entry point is `src/lib.rs`. [Mobile project structure](https://tauri.app/start/project-structure/) | The runtime and plugin interface are TypeScript/JavaScript. It adds a second toolchain to this Rust workspace. [Capacitor documentation](https://capacitorjs.com/docs) |
| Hosted HelloOrbit web app | `on_navigation` can allow the trusted origin and cancel other navigation. Capabilities deny commands by default. [Navigation callback](https://tauri.app/develop/plugins/), [capabilities](https://tauri.app/reference/acl/capability/) | `server.url` loads an external URL, but its configuration reference says it is for live-reload and is **“not intended for use in production”**. `allowNavigation` has the same warning. The normal production model bundles local web assets. [Capacitor config](https://capacitorjs.com/docs/config) |
| External links | Return `false` from `on_navigation`, then use the official opener plugin for the system browser. The opener scope can allow selected URLs. [Opener](https://tauri.app/plugin/opener/) | External URLs open in the system browser by default. The InAppBrowser plugin can use Custom Tabs and SFSafariViewController. [InAppBrowser](https://capacitorjs.com/docs/apis/inappbrowser) |
| Sign-in in a web view | First-party HTTPS sign-in can use a `Secure`, `HttpOnly`, `SameSite` cookie in the web view. OAuth providers must use the system browser, not an embedded web view. No token enters native logs or local storage. | Same browser and cookie constraints. The native side is a separate TypeScript/Swift/Kotlin boundary. |
| Push | The official notification plugin sends local notifications on Android and iOS. The checked official plugin list has no APNs/FCM remote-push plugin. Defer remote push behind a default-off flag and write one narrow native plugin when the server contract exists. [Notification plugin](https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/notification) | Official remote push plugin: APNs on iOS and FCM on Android. This is Capacitor's strongest advantage. [Push Notifications](https://github.com/ionic-team/capacitor-plugins/tree/main/push-notifications) |
| Microphone for voice | Use standard `getUserMedia` only after a user action. Add `NSMicrophoneUsageDescription` on iOS and `RECORD_AUDIO` plus the Android WebView permission callback. The app must deny capture when permission is denied. No background or wake-word capture. | Same web API and platform permission work. A plugin is not needed for the web view path. |
| Deep links | The official deep-link plugin handles HTTPS app links and custom schemes on Android and iOS. It needs `assetlinks.json` and the Apple associated-domain file. Validate the path and query before routing. [Deep-link plugin](https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/deep-link) | The App plugin's `appUrlOpen` handles App Links, Universal Links, and custom schemes. [Deep links](https://capacitorjs.com/docs/guides/deep-links) |
| Offline and error screens | A bundled local page can show a calm offline state, retry, and support link. The shell must not cache private assistant pages for offline use. | Same. The Network plugin can report connection changes, but network state is not proof that the server is reachable. [Network plugin](https://github.com/ionic-team/capacitor-plugins/tree/main/network) |
| Safe storage | No token is stored in the first shell. The official Stronghold plugin supports Android and iOS for later encrypted storage; OS Keychain/Keystore remains preferred for small secrets. [Stronghold](https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/stronghold) | Preferences uses `UserDefaults` and `SharedPreferences`, and its documentation says it is for lightweight data, not a database. It is not a secret store. Use native Keychain/Keystore or an audited storage plugin. [Preferences](https://github.com/ionic-team/capacitor-plugins/tree/main/preferences) |
| Build on this Linux host | Android needs the SDK, NDK, build tools, Java, and Rust Android targets. iOS needs macOS and Xcode. Neither mobile SDK is present here. | Android has the same SDK/Java requirement. iOS still needs macOS/Xcode. `server.url` is not a production shortcut. |

Tauri wins on repository fit, production hosted-web-view semantics, and a default-deny native boundary. Capacitor wins on ready-made remote push and a broader plugin catalog. That advantage does not justify a second toolchain or an official production-mode warning for this hosted shell.

## Store rules that shape the shell

| Store rule | Consequence for this shell |
|---|---|
| Apple [4.2 Minimum Functionality](https://developer.apple.com/app-store/review/guidelines/#minimum-functionality): “Your app should include features, content, and UI that elevate it beyond a repackaged website.” | The app must offer native push registration, deep links, permission handling, offline recovery, and assistant-specific interactions. A plain website wrapper is not enough. |
| Apple [2.5.2](https://developer.apple.com/app-store/review/guidelines/#software-requirements): apps must be self-contained and may not “download, install, or execute code which introduces or changes features or functionality of the app”. | Bundle the shell and its bridge. Remote content may be data and web UI, not downloaded native code or a second native plugin. |
| Apple [2.5.6](https://developer.apple.com/app-store/review/guidelines/#software-requirements): “Apps that browse the web must use the appropriate WebKit framework and WebKit JavaScript.” | Use `WKWebView` on iOS. Do not add another browser engine. |
| Apple [4.8 Login Services](https://developer.apple.com/app-store/review/guidelines/#login-services): third-party or social primary login needs an equivalent privacy-preserving option; the exception covers an app that “exclusively uses your company’s own account setup and sign-in systems”. | Keep HelloOrbit account sign-in first-party. If Google, Apple, or another social login becomes a primary login, review the extra login requirement before release. |
| Apple [5.1.1](https://developer.apple.com/app-store/review/guidelines/#data-collection-and-storage): privacy policy, consent, data minimization, and account deletion for apps that support account creation. | Put the privacy link in the app, request microphone access only on demand, and provide account deletion in the web product before store submission. |
| Google Play [Webviews and Affiliate Spam](https://support.google.com/googleplay/android-developer/answer/9899034?hl=en): “We don’t allow apps whose primary purpose is to … provide a webview of a website without permission from the website owner or administrator.” | HelloOrbit owns the site. Keep a record of that ownership with the release evidence. The app must still provide the native functions above. |
| Google Play [Functionality, Content, and User Experience](https://support.google.com/googleplay/android-developer/answer/9898783?hl=en): no “apps that don't install or install but don't load or respond to the user.” | The offline and error screens, retry action, accessible layout, and device tests are release requirements. |
| Google Play [Device and Network Abuse](https://support.google.com/googleplay/android-developer/answer/9888379?hl=en): a violation includes a web view with a JavaScript interface that “loads untrusted web content (for example, http:// URL) or unverified URLs obtained from untrusted sources”. | Load only the fixed HTTPS origin, never an HTTP URL or an intent-supplied URL. Use Tauri's typed IPC rather than an Android JavaScript interface, and keep it to one small audited contract. |
| Google Play [User Data](https://support.google.com/googleplay/android-developer/answer/9888076?hl=en) and [Permissions](https://support.google.com/googleplay/android-developer/answer/12579724?hl=en): microphone data is sensitive user data; use runtime permissions, HTTPS, disclosure, consent, and deletion. | Ask only while the user holds the voice control. Do not log audio, transcripts, tokens, or page content. Publish a privacy policy and account/data deletion path. |
| Google OAuth [native-app guidance](https://developers.google.com/identity/protocols/oauth2/native-app#authorization-errors-disallowed-useragent): `disallowed_useragent` occurs when authorization runs in an embedded user-agent; use the system browser, AppAuth, or a supported native library. | Open third-party identity pages in the system browser. Return through a validated HTTPS app link. Do not work around the provider block. |

## First-shell boundary

- Navigation: allow only the HTTPS origin `https://helloorbit.app`. Allow the bundled shell's own local assets. Open every other HTTP(S) link in the system browser. Reject credentials in URLs, control characters, and lookalike hosts.
- Bridge: one typed request/response contract, with no token operation. The first contract exposes shell information and an external-link request. No raw Android JavaScript interface, no wildcard command permission, and no token in logs.
- Sign-in: the web product owns the first-party session cookie. Third-party OAuth uses the system browser. The shell never receives an access token in its bridge or log output.
- Offline/error: bundled local screen with Retry and an Open HelloOrbit action. Do not cache assistant pages or show a token in an error.
- Reachability: a network failure, a timeout, or an aborted request shows the offline screen. The browser hides the HTTP status of a `no-cors` response, so the shell cannot read it. Every HTTP response, including 4xx and 5xx, therefore counts as reachable. A status-aware probe needs a CORS-readable response and a supporting server change. Do not change the server in this shell task. Keep the timeout and abort behavior.
- Flags: `mobile-shell` is off by default. Remote push is not implemented until its server contract and review exist.
- Not in scope: store accounts, signing, upload, production changes, or a new SQL migration.

## Linux advisory record

Date: 2026-12-16

The default-off `mobile-shell` feature adds two advisories to the Linux Tauri GTK/WebKit graph:

- `glib 0.18.5`, `RUSTSEC-2024-0429`: unsound `VariantStrIter` iterator implementations.
- `proc-macro-error 1.0.4`, `RUSTSEC-2024-0370`: an unmaintained build dependency.

Both are present only in the `x86_64-unknown-linux-gnu` graph. They are absent from the Android and iOS graphs and from the separate `stardust` desktop package. No `VariantStrIter` call path was demonstrated. Track Tauri and GTK updates that remove these warnings. Keep the warnings visible. This record adds no audit ignore.

Update, 2026-12-18: Tauri 2.13.1 uses `gtk 0.19` and `glib 0.22.11`. Both advisories above are gone from the lockfile.

## Decision record

Choose Tauri 2. Build the shared Rust logic and tests on Linux. Document the Android SDK/NDK and iOS/Xcode gaps. Add native push and OS-backed secret storage only when a reviewed task needs them.