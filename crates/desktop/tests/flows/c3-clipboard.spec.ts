// C3 — clipboard seed (desktop → device, `send_clipboard`), redesign §6.1:
//   1. The control is present with an Android-scoped accessible name and is
//      a real roving member of the dock (exactly one tab stop; placement
//      pin: after Screenshot, before Settings).
//   2. Click flow: `navigator.clipboard.readText()` inside the user gesture →
//      PREVIEW popover (editable field) → "Send to phone" →
//      `invoke("send_clipboard", { serial, text })` → the popover's "Sent"
//      confirmation, which is the ONLY success voice (x: the old toolbar's
//      success toast is gone — two confirmations for one action). The
//      stubbed content must never reach the DOM text or
//      the console (password/2FA-class data — AGENTS rule); the preview
//      FIELD is the one sanctioned surface (spec §6.1).
//   3. Client-side guards: empty clipboard, over-cap paste, and a byte-cap
//      (not char-count) violation all toast WITHOUT invoking (and never
//      open the popover); a denied read and a missing readText API toast
//      their reason without invoking.
//   4. A rejected command surfaces an error toast, never claims success,
//      and the popover stays on the form (no "Sent").
//   5. No session → the clipboard pill is honestly disabled ("Connect a
//      device first") and a click never touches the OS clipboard.
// The iOS / paused honest-disable pins live beside their nav siblings in
// u2-controls.spec.ts — same states, one matrix.
//
// Runs against the vite dev server with the zero-app-seam Tauri mock.

import { test, expect, type Page } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  feedFrame,
  waitForFrameSettle,
  stubClipboard,
  clipboardReads,
  readClipboardSends,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

/** Marker standing in for password/2FA-class clipboard content — it must
 *  never appear in rendered TEXT or the console, only as the invoke payload
 *  and the preview field's value. */
const SECRET = "SECRET-C3-PASTE-7f2a9c";

const CLIP = '[data-key="clipboard"]';

/** The dock is PERMANENT (redesign §1.1 — no auto-hide); kept as a visible
 *  settle so call sites read the same. */
async function revealToolbar(page: Page): Promise<void> {
  await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);
}

/** The §6.1 preview popover (opens only when a read succeeded). */
const pop = (page: Page) =>
  page.locator('[role="dialog"][aria-label="Send clipboard"]');

/** All visible toast text — avoids Playwright strict-mode on multi-toast
 *  locators and lets a test assert what must NOT be claimed. */
const toastText = (page: Page): Promise<string> =>
  page.locator("[data-sonner-toast]").allInnerTexts().then((t) => t.join("\n"));

/** body text EXCLUDING input values (input.value is not innerText — the
 *  preview field is the one sanctioned place the content may live). */
const bodyText = (page: Page): Promise<string> => page.locator("body").innerText();

/** §6.1/C3: the real `send_clipboard` opens with an UNCONDITIONAL
 *  `require_sas_verified` gate (commands/input.rs), so the pill is honestly
 *  disabled until the fingerprint is verified — the old "Require-SAS setting
 *  off ⇒ pill enabled" contract was the bug (CR r3 🟡4). These tests exercise
 *  the ENABLED flow, so they ride the app's own TOFU auto-trust event (the
 *  same `session:auto-trusted` a trusted peer emits) instead of a setting
 *  that never gated the command. */
async function openVerifiedSession(page: Page): Promise<Error[]> {
  const pageErrors = await openMirrorSession(page, "fit");
  await page.evaluate(() =>
    window.__TAURI_MOCK__.emit("session:auto-trusted", "MOCKUSB1"),
  );
  await feedFrame(page, FRAME_W, FRAME_H);
  await waitForFrameSettle(page);
  return pageErrors;
}

test.describe("C3 — clipboard control", () => {
  test("present with an Android-scoped name, roving stop after Screenshot", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await revealToolbar(page);

    const btn = page.locator(CLIP);
    await expect(btn).toBeVisible();
    // Enabled name carries the Android-only scope (iOS has no receive arm).
    await expect(btn).toHaveAttribute(
      "aria-label",
      "Send clipboard text to phone (Android only)",
    );
    await expect(btn).toHaveAttribute("title", "Send clipboard text to phone (Android only)");
    await expect(btn).not.toHaveAttribute("aria-disabled", "true");

    // Roving: exactly ONE tab stop across the dock (P4 blocker 2), and the
    // placement pin — dock order is connect · screenshot · clipboard ·
    // settings (§1.1; nav moved to the session menu).
    await expect(page.locator('[role="toolbar"] [data-key][tabindex="0"]')).toHaveCount(1);
    const order = await page.$$eval('[role="toolbar"] [data-key]', (els) =>
      els.map((e) => e.getAttribute("data-key")),
    );
    expect(order.slice(0, 4)).toEqual(["connect", "screenshot", "clipboard", "settings"]);
    // …and it is arrow-reachable from its dock sibling.
    await page.locator('[data-key="screenshot"]').focus();
    await page.keyboard.press("ArrowRight");
    expect(
      await page.evaluate(() => document.activeElement?.getAttribute("data-key")),
    ).toBe("clipboard");
    expect(pageErrors).toEqual([]);
  });

  test("click reads in-gesture, preview opens, Send invokes send_clipboard — content never in DOM text", async ({
    page,
  }) => {
    const consoleLines: string[] = [];
    page.on("console", (m) => consoleLines.push(m.text()));
    const pageErrors = await openVerifiedSession(page);
    await stubClipboard(page, "text", SECRET);
    await revealToolbar(page);

    await page.locator(CLIP).click();

    // §6.1: the pill opens the PREVIEW (the read happened in the gesture).
    await expect(pop(page)).toBeVisible();
    expect(await clipboardReads(page)).toBe(1); // exactly one OS read, in the gesture
    // The field carries the text (the sanctioned surface — value, not text).
    await expect(page.getByLabel("Text to send to the phone")).toHaveValue(SECRET);
    // Nothing sent yet — the preview is the confirmation shell.
    expect(await readClipboardSends(page)).toEqual([]);

    // Send → invoke with the (possibly edited) field content.
    await page.getByRole("button", { name: "Send to phone" }).click();
    await expect.poll(() => readClipboardSends(page).then((l) => l.length)).toBe(1);
    const sends = await readClipboardSends(page);
    expect(sends[0].serial).toBe("MOCKUSB1");
    expect(sends[0].text).toBe(SECRET); // invoke payload — asserted in-page only

    // Success states THAT it was sent, never WHAT — and it states it ONCE:
    // (x) dropped the success toast (the old toolbar's only confirmation
    // surface), so the popover's "Sent" block is now THE voice. The
    // no-toast assertion is the regression pin for that removal, and the
    // no-leak check still holds (no toast = nothing to leak into).
    await expect(pop(page).getByText("Sent")).toBeVisible();
    expect(await toastText(page)).not.toContain("sent to phone");
    expect(await toastText(page)).not.toContain(SECRET);

    // No leakage in rendered TEXT or console (the field value is the one
    // exception the spec sanctions).
    expect(await bodyText(page)).not.toContain(SECRET);
    expect(consoleLines.join("\n")).not.toContain(SECRET);
    expect(pageErrors).toEqual([]);
  });

  test("editing the field before Send sends the EDIT (re-validated)", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await stubClipboard(page, "text", "ORIGINAL-CLIPBOARD-TEXT");
    await revealToolbar(page);

    await page.locator(CLIP).click();
    await expect(pop(page)).toBeVisible();
    // The field is EDITABLE (§6.1) — overwrite it entirely.
    const field = page.getByLabel("Text to send to the phone");
    await field.fill("edited-before-send");
    await page.getByRole("button", { name: "Send to phone" }).click();

    await expect.poll(() => readClipboardSends(page).then((l) => l.length)).toBe(1);
    expect((await readClipboardSends(page))[0].text).toBe("edited-before-send");
    expect(pageErrors).toEqual([]);
  });

  test("guards: empty, over-cap and byte-cap pastes never invoke (no popover)", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await revealToolbar(page);
    const btn = page.locator(CLIP);

    // Empty clipboard → gentle toast, no invoke, no popover.
    await stubClipboard(page, "empty");
    await btn.click();
    await expect.poll(() => toastText(page)).toContain("Clipboard is empty");
    expect(await readClipboardSends(page)).toEqual([]);
    await expect(pop(page)).toHaveCount(0);

    // 262145 bytes (cap + 1) → size-only toast, no invoke, no content echoed.
    await stubClipboard(page, "over-cap");
    await btn.click();
    await expect.poll(() => toastText(page)).toContain("too large — max 256 KiB");
    expect(await readClipboardSends(page)).toEqual([]);
    await expect(pop(page)).toHaveCount(0);

    // …and the guard is NOT over-strict: exactly 262144 bytes is inside the
    // cap and must still reach the preview (backend re-validates regardless).
    await stubClipboard(page, "at-cap");
    await btn.click();
    await expect(pop(page)).toBeVisible();
    await page.getByRole("button", { name: "Send to phone" }).click();
    await expect.poll(() => readClipboardSends(page).then((l) => l.length)).toBe(1);
    expect((await readClipboardSends(page))[0].text).toHaveLength(262144);
    expect(await bodyText(page)).not.toContain("aaaa");
    expect(pageErrors).toEqual([]);
  });

  test("cap is BYTES, not chars: 200 000 chars (400 000 UTF-8 bytes) never invoke", async ({
    page,
  }) => {
    // Fresh page so the "too large" toast below is THE only toast — polling
    // a message an earlier case already showed would prove nothing.
    const pageErrors = await openVerifiedSession(page);
    await stubClipboard(page, "multibyte");
    await revealToolbar(page);

    await page.locator(CLIP).click();

    // A naive .length check (200 000 < 262 144) would wave this through —
    // the byte count decides, and the toast proves the guard branch ran.
    await expect.poll(() => toastText(page)).toContain("too large — max 256 KiB");
    expect(await clipboardReads(page)).toBe(1);
    expect(await readClipboardSends(page)).toEqual([]);
    await expect(pop(page)).toHaveCount(0);
    expect(await bodyText(page)).not.toContain("éé");
    expect(pageErrors).toEqual([]);
  });

  test("read denied or API unavailable → reason toast, no invoke, no popover", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await revealToolbar(page);
    const btn = page.locator(CLIP);

    await stubClipboard(page, "denied");
    await btn.click();
    await expect.poll(() => toastText(page)).toContain("Couldn't read the clipboard");
    expect(await readClipboardSends(page)).toEqual([]);
    await expect(pop(page)).toHaveCount(0);

    // No readText at all (the WebKitGTK unknown) — degrades to a toast.
    await stubClipboard(page, "missing");
    await btn.click();
    await expect.poll(() => toastText(page)).toContain("Clipboard reading isn't available");
    expect(await readClipboardSends(page)).toEqual([]);
    await expect(pop(page)).toHaveCount(0);
    expect(pageErrors).toEqual([]);
  });

  test("rejected send_clipboard → error toast, no Sent block, never a success claim", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await stubClipboard(page, "text", SECRET);

    // The mock resolves everything by default — wrap invoke (a11y
    // parkDashboard pattern). `original` runs FIRST so the call is still
    // recorded (proving the button DID reach the backend path); only the
    // RESPONSE is replaced with a backend-shaped SAS rejection.
    await page.evaluate(() => {
      const internals = (window as any).__TAURI_INTERNALS__;
      const original = internals.invoke.bind(internals);
      internals.invoke = (cmd: string, args: unknown) => {
        const result = original(cmd, args);
        return cmd === "send_clipboard"
          ? Promise.reject(
              "SAS fingerprint not verified — verify the fingerprint before sending input",
            )
          : result;
      };
    });
    await revealToolbar(page);
    await page.locator(CLIP).click();
    await expect(pop(page)).toBeVisible();
    await page.getByRole("button", { name: "Send to phone" }).click();

    await expect.poll(() => readClipboardSends(page).then((l) => l.length)).toBe(1);
    await expect.poll(() => toastText(page)).toContain("Couldn't send clipboard text");
    expect(await toastText(page)).not.toMatch(/sent to phone/i);
    // The failure must NOT flip the popover to its "Sent" confirmation.
    await expect(pop(page).getByText("Sent")).toHaveCount(0);
    await expect(pop(page).getByRole("button", { name: "Send to phone" })).toBeVisible();
    expect(await bodyText(page)).not.toContain(SECRET);
    expect(pageErrors).toEqual([]);
  });

  test("Esc closes the preview without sending; the text dies with it", async ({
    page,
  }) => {
    const pageErrors = await openVerifiedSession(page);
    await stubClipboard(page, "text", SECRET);
    await revealToolbar(page);

    await page.locator(CLIP).click();
    await expect(pop(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(pop(page)).toHaveCount(0);
    expect(await readClipboardSends(page)).toEqual([]);
    // Reopening re-reads (a fresh gesture) — the old copy is gone.
    await page.locator(CLIP).click();
    await expect(pop(page)).toBeVisible();
    expect(await clipboardReads(page)).toBe(2);
    expect(pageErrors).toEqual([]);
  });

  test("no session → the clipboard pill is honestly disabled and never reads", async ({
    page,
  }) => {
    const pageErrors: Error[] = [];
    page.on("pageerror", (e) => pageErrors.push(e));
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");

    // Redesign §1.1: the dock renders in EVERY state — the control is
    // present but honestly disabled with the reason in its name.
    const btn = page.locator(CLIP);
    await expect(btn).toBeVisible({ timeout: 10000 });
    await expect(btn).toHaveAttribute("aria-disabled", "true");
    await expect(btn).toHaveAttribute(
      "aria-label",
      "Send clipboard text to phone — Connect a device first",
    );
    await stubClipboard(page, "text", SECRET);
    await btn.click({ force: true }); // aria-disabled refuses plain clicks — forcing IS the point
    expect(await clipboardReads(page)).toBe(0);
    expect(await readClipboardSends(page)).toEqual([]);
    expect(pageErrors).toEqual([]);
  });

  test("require-SAS setting OFF does NOT enable the pill — unverified session stays honestly disabled", async ({
    page,
  }) => {
    // CR r4 🟡3: `send_clipboard`'s `require_sas_verified` gate is
    // UNCONDITIONAL (commands/input.rs), so the pill must key off
    // `!session.sasVerified` ALONE — not off the Require-SAS setting, which
    // never gated the command. The old "setting off ⇒ pill enabled ⇒ every
    // send fails" contract was the bug (CR r3 🟡4).
    // openMirrorSession's DEFAULT seed is the exact repro: requireSas
    // defaults to false AND no `session:auto-trusted` is emitted, so the
    // session is live but UNVERIFIED.
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await revealToolbar(page);

    const btn = page.locator(CLIP);
    await expect(btn).toBeVisible();
    await expect(btn).toHaveAttribute("aria-disabled", "true");
    // The reason names the FIX (verify), not the setting that never gated it.
    await expect(btn).toHaveAttribute(
      "aria-label",
      "Send clipboard text to phone — Verify the device first",
    );

    // A forced click (aria-disabled refuses plain ones) must not touch the OS
    // clipboard and must never invoke send_clipboard.
    await stubClipboard(page, "text", SECRET);
    await btn.click({ force: true });
    expect(await clipboardReads(page)).toBe(0);
    expect(await readClipboardSends(page)).toEqual([]);
    expect(pageErrors).toEqual([]);
  });
});
