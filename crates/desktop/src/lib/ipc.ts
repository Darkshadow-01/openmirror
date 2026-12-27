import { invoke as rawInvoke } from "@tauri-apps/api/core";

/** Typed `invoke` wrapper (M1) over the specta-generated bindings.
 *
 *  Call sites keep the exact shape they already use — `invoke("forward_port",
 *  { serial, port })` — with raw-invoke *throwing* semantics preserved. That
 *  throwing behaviour is deliberate: the generated `commands.*` methods instead
 *  return a `Result` union (`{status:"ok"|"error"}`), which would silently
 *  defeat every `.catch()` / try-catch at the call sites.
 *
 *  What is derived from Rust vs hand-kept:
 *   - Command NAME  → derived (`SnakeCase<keyof typeof commands>`), so a Rust
 *                     rename/removal shifts the union and breaks the call site.
 *   - RETURN type   → derived (generated method, `Result` unwrapped to its Ok
 *                     value — a real Err rejects, so it never resolves).
 *   - ARGS object   → hand-kept below. tauri-specta emits command params as
 *                     POSITIONAL args, erasing the object-key names the IPC
 *                     layer uses, so the shapes can't be recovered from types.
 *                     Renames/adds/removes are still caught via the derived
 *                     union; the one gap is a pure param rename *inside* an
 *                     unchanged command (see §M1 note in the changelog).
 */

type Commands = typeof import("../bindings").commands;
type TouchInput = import("../bindings").TouchInput;
type MultiTouchInput = import("../bindings").MultiTouchInput;

// camelCase → snake_case: the wire name Rust registers for each command.
// Tuned for these camelCase names (no consecutive capitals, which would split
// per-letter); all current commands satisfy that.
type Snake<S extends string> = S extends `${infer F}${infer R}`
  ? R extends Uncapitalize<R>
    ? `${Lowercase<F>}${Snake<R>}`
    : `${Lowercase<F>}_${Snake<Uncapitalize<R>>}`
  : S;

/** Every registered IPC command name, derived from the generated `commands`. */
export type CommandName = Snake<keyof Commands & string>;

// snake_case wire name → the camelCase method whose signature types it.
type CamelFor<N extends CommandName> = {
  [K in keyof Commands]: Snake<K & string> extends N ? K : never;
}[keyof Commands];

// Unwrap the generated `Result<T,E>` down to what raw `invoke` resolves with:
// the Ok value (a real Err rejects/throws, so it never appears in the resolved
// type). A non-Result (infallible command) passes through untouched.
type Unwrap<R> = R extends { status: "ok"; data: infer D }
  ? D
  : R extends { status: "error" }
    ? never
    : R;

type CmdReturn<N extends CommandName> =
  ReturnType<Commands[CamelFor<N>]> extends Promise<infer R> ? Unwrap<R> : never;

// Hand-kept arg-object shapes (see §M1 note above). Only commands that take
// args appear here; the rest resolve to `[]` (no args allowed).
type ArgsMap = {
  diagnose_connection: {
    transport?: string | null;
    host?: string | null;
    port?: number | null;
    fingerprint?: string | null;
  };
  pair_wireless_device: {
    host: string;
    pairingPort: number;
    pairingCode: string;
    connectPort: number;
  };
  forward_port: { serial: string; port: number };
  establish_forward: { serial: string; port: number };
  set_app_setting: { key: string; value: string };
  start_raw_session: { serial: string; port: number };
  stop_session: { serial: string };
  reject_fingerprint: { serial: string };
  send_touch: { serial: string; input: TouchInput };
  send_multi_touch: { serial: string; input: MultiTouchInput };
  send_key: {
    serial: string;
    code: string;
    action: string;
    modifiers?: number | null;
    character?: string | null;
  };
  send_text: { serial: string; text: string };
  send_keycode: { serial: string; keycode: number; action: string };
  send_scroll: { serial: string; hscroll: number; vscroll: number };
  send_device_control: { serial: string; action: string };
  send_input_mode: { serial: string; mode: string };
  send_relative_mouse: {
    serial: string;
    dx: number;
    dy: number;
    buttons: number;
  };
  send_rotate: { serial: string; rotation: number };
  take_screenshot: { serial: string };
  create_lan_pairing_qr: { host: string; port: number; ttlMs?: number | null };
  discover_lan_devices: { timeoutMs: number | null };
  save_lan_endpoint: {
    endpoint: import("../bindings").LanEndpointPayload;
  };
  pair_lan_device: {
    host: string;
    port: number;
    label?: string | null;
    attemptToken?: string | null;
  };
  pair_lan_device_qr: {
    uri: string;
    label?: string | null;
    attemptToken?: string | null;
  };
  cancel_lan_pairing: { attemptToken: string };
  delete_saved_lan_endpoint: { fingerprint: string };
  rename_paired_device: { fingerprint: string; nickname: string };
  set_paired_device_prefs: {
    fingerprint: string;
    codec: string;
    maxSize: number;
    maxFps: number;
    bitrateKbps: number;
  };
  set_paired_device_permissions: {
    fingerprint: string;
    permissions: import("../bindings").PairedDevicePermissionsPayload;
  };
  get_device_video_capabilities: { fingerprint: string };
  forget_paired_device: { fingerprint: string };
  list_session_history: { limit?: number | null };
  sync_clipboard: { text: string; sha256: string };
  send_notification_reply: { id: number; text: string };
  send_file: {
    transferId: string;
    fileName: string;
    dataBase64: string;
    sha256: string;
  };
  cancel_file_transfer: { transferId: string };
  pause_file_transfer: { transferId: string };
  resume_file_transfer: { transferId: string };
};

/** Invoke a registered command with throwing (raw-invoke) semantics.
 *  Args are required for commands that take them and forbidden otherwise. */
export function invoke<N extends CommandName>(
  name: N,
  ...args: N extends keyof ArgsMap ? [args: ArgsMap[N]] : []
): Promise<CmdReturn<N>> {
  return rawInvoke(name, ...args) as Promise<CmdReturn<N>>;
}
