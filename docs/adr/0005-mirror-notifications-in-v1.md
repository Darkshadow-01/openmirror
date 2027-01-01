# Mirror Notifications are in v1

Encrypted **Mirror Notification** forwarding (phone → Host) joins the v1 surface, amending ADR 0004, because a mirrored phone with a blank screen otherwise hides incoming notifications. The Companion forwards newly posted notifications as a new encrypted `FrameKind::Notification` (`0x0A`) on the existing session (app, title, text only; no backfill, updates, actions, icons, or history), and the Host shows them as transient in-window banners kept in memory only. Notification access is an optional Companion onboarding card; without it, mirroring and control still work. This changes the cross-language contract, so `docs/protocol-v1.md`, Rust `crates/core`, Kotlin `protocol/`, and shared fixtures change together.

## Considered Options

- Keep notifications out of v1 (ADR 0004): rejected because a connected phone hides its own screen and the user loses notification awareness.
- OS-native desktop notifications: rejected because the OS notification center would persist content outside OpenMirror and add a platform dependency.
- Open the phone's notification shade from the Host (`Nav.Notifications`): kept as the separate existing control, but rejected as the alert mechanism because the phone screen is mirrored, not the notification UI.
