import { invoke } from "@tauri-apps/api/core";

/** §4.1 / S4 — the two fingerprint actions, ONE implementation with two
 *  entries (the sheet's §4.1 block and the on-frame S4 prompt) — the same
 *  rule as the connect pill. The store flips around them stay with the
 *  caller: each entry owns a different surface (verify → `sasVerified`,
 *  reject → session disconnected). */
export async function verifyFingerprint(): Promise<void> {
  await invoke("verify_fingerprint");
}

/** Reject → S1 (§1.3; the backend writes the `sas_rejected` audit row). The
 *  caller tears the session down — this only issues the command. */
export async function rejectFingerprint(serial: string): Promise<void> {
  await invoke("reject_fingerprint", { serial });
}
