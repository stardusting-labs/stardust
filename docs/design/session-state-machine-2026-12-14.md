# Session state machine

Date: 2026-12-14

Status: first increment. `stardust-core::session_state` owns the states,
transition function, effects, and tests. The tray, settings, CLI, timer, and
launch window will use it in the next increments; the existing flow code stays
in place until each surface is moved and tested.

## Why

Desktop API v1 gives a 300-second bearer and no refresh or revoke route. The
launch window, timer sign-in, tray, keychain, and CLI each handle part of the
session today. Users see one session. A duplicate click, an offline poll, or a
keychain failure must not make one surface disagree with another.

## States

| State | Meaning |
| --- | --- |
| `SignedOut` | No usable token and no active attempt |
| `RequestingCode` | A device code request is running |
| `WaitingForApproval` | The user code is visible and polling is active |
| `SignedIn` | A token is saved; `expires_at` is its capped expiry |
| `Expired` | The code or token expired; sign in again |
| `Unavailable` | Offline polling continues, or the service/route is unavailable |
| `Failed` | The user denied the request, or the keychain did not take the token |

`SessionDetail` records `Offline`, `ServiceUnavailable`, `Denied`, or
`KeychainFailed` for wording. It does not create another session.

## Events and effects

All entry points use `Session::apply(event, now) -> Transition`. A transition
contains the next `Session` and zero or more effects:

- `RequestCode`: ask HelloOrbit for a device code
- `StopPolling`: drop the local attempt; HelloOrbit has no cancel route, so the code
  remains valid until it expires
- `ClearSavedToken`: remove the local bearer
- `CloseSignInWindow`: close the launch window

The machine performs no effect itself. This keeps keychain and network work in
one place and makes every transition testable without a display.

## Transition table

| Current state | Event | Next state | Effects |
| --- | --- | --- | --- |
| any | `SignOut` | `SignedOut` | stop, clear token, close window |
| any | `ServerRejected` (401) | `SignedOut` | stop, clear token, close window |
| any | `ExistingToken { expires_at > now }` | `SignedIn` | none |
| any | `ExistingToken { expires_at <= now }` | `Expired` | clear token |
| `SignedIn` | `Tick` at or past expiry | `Expired` | clear token |
| `SignedIn` | `Tick` before expiry | `SignedIn` | none |
| `SignedOut` | `StartSignIn` | `RequestingCode` | request code |
| `Expired`, `Failed` | `StartSignIn` or `RequestNewCode` | `RequestingCode` | request code |
| `RequestingCode`, `WaitingForApproval` | `StartSignIn` | unchanged | none; focus existing window |
| `RequestingCode` | `RequestNewCode` | `RequestingCode` | request code |
| `WaitingForApproval` | `RequestNewCode` | `RequestingCode` | stop, request code |
| `RequestingCode` | `CodeIssued` | `WaitingForApproval` | none; the flow starts polling |
| `RequestingCode` | `PollOffline` | `Unavailable(Offline)` | none |
| `RequestingCode` | `ServiceUnavailable` | `Unavailable(ServiceUnavailable)` | none |
| `WaitingForApproval` | `PollPending` | unchanged | none |
| `WaitingForApproval` | `PollOffline` | `Unavailable(Offline)` | none; polling continues |
| `Unavailable(Offline)` | `PollPending` | `WaitingForApproval` | none |
| `Unavailable(Offline)` | `StartSignIn` | unchanged | none; focus existing window |
| `Unavailable(ServiceUnavailable)` | `StartSignIn` | `RequestingCode` | request code |
| `WaitingForApproval`, `Unavailable(Offline)` | `Approved { expires_at > now }` | `SignedIn` | stop, close window |
| `WaitingForApproval`, `Unavailable(Offline)` | `Approved { expires_at <= now }` | `Expired` | stop, clear token |
| `WaitingForApproval` | `Denied` | `Failed(Denied)` | stop |
| `RequestingCode`, `WaitingForApproval`, `Unavailable` | `CodeExpired` | `Expired` | stop, clear token |
| `WaitingForApproval`, `Unavailable` | `KeychainFailed` | `Failed(KeychainFailed)` | stop |
| `RequestingCode`, `WaitingForApproval`, `Unavailable` | `Cancel` | `SignedOut` | stop, close window |
| any other combination | event | unchanged | none |

A late approval is covered by the last row: after `SignedOut`, `Expired`,
`Failed`, or a newer `SignedIn`, it changes nothing.

## Invariants

- Only `SignedIn` carries an expiry.
- A signed-in session stays signed in until that expiry.
- A 401 always clears the local bearer. No refresh attempt exists.
- Sign-out and cancel stop local polling. They do not claim to revoke a code
  on HelloOrbit.
- Demo mode never reads, writes, or clears the real keychain.
- A failed keychain delete leaves the UI signed in.

## Next increments

1. Move `LivePet` session fields to this machine, then make the tray,
   settings, CLI, timer, and launch window dispatch the same events.
2. Replace the launch window's duplicate stage tracking with the machine's
   state, while keeping its display-only countdown and focus model.
3. Add keychain-backed integration tests on each OS and record the evidence
   separately from loopback tests. The manual tests now exist in
   `crates/stardust/src/keychain.rs`. Linux passed against a private GNOME
   Keyring 46.1 Secret Service store on 2026-12-15. macOS and Windows still
   need their own runs.
4. Show the five-minute expiry in tray and settings text without exposing
   token data. Both surfaces now use the server expiry in the configured time
   zone, with fallback copy for the 300-second limit. Text and model tests
   cover the wording; OS UI acceptance remains with the platform evidence.