// Session flow tests: device discovery, connect, SAS verification, disconnect.
// Requires the Tauri mock (installTauriMock) — the real app only talks to
// Tauri invoke, and a bare page has no __TAURI_INTERNALS__.
//
// Redesign §1: there is no router — the surface swaps in-place (hint card ⇄
// SessionView). URL assertions from the route era are replaced with surface-
// state assertions (canvas visible ⇄ hint card visible).

import { test, expect } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  feedFrame,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

test.describe("Surface - Device Discovery", () => {
  test("shows hint card when no devices", async ({ page }) => {
    // Mock + discovery seeded empty: a bare goto has no __TAURI_INTERNALS__,
    // discovery rejects, and the hint shows its "ADB error" variant instead
    // of the "Plug in a device" copy this test is about.
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await page.waitForLoadState("networkidle");

    // Empty state with the no-device guidance is visible
    await expect(page.locator("text=Plug in a device").first()).toBeVisible({
      timeout: 10000,
    });
  });

  test("connect popover sections render (USB / network / recent)", async ({
    page,
  }) => {
    await installTauriMock(page, "fit", { autoConnectUsb: false });
    await page.goto("/");
    await page.locator('[data-key="connect"]').click();
    const pop = page.locator('[role="dialog"][aria-label="Connect a device"]');
    await expect(pop).toBeVisible();
    // USB section heading (the discovered MOCKUSB1 card lives under it).
    // Scoped to the heading role: a bare text=USB also matches the MOCKUSB1
    // card name and its transport badge (strict-mode ×3 on the new surface).
    await expect(pop.getByRole("heading", { name: "USB" })).toBeVisible();
    // Device cards are clickable (real Connect buttons, enabled).
    const connectButtons = pop.locator("button:has-text('Connect')");
    expect(await connectButtons.count()).toBeGreaterThan(0);
  });
});

test.describe("Session Flow - Connection", () => {
  test("auto-connect swaps the surface into the session (no navigation)", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");

    // The canvas IS the session state now (redesign §1: S3/S5 = SessionView
    // in-place; the URL never changes).
    await expect(page.locator("#mirror-canvas")).toBeVisible();
    await expect(page).toHaveURL("/");
  });

  test("hint card owns the pre-session state (no canvas yet)", async ({
    page,
  }) => {
    // No devices + no auto-connect: the surface stays on S1.
    await installTauriMock(page, "fit", { noDevices: true });
    await page.goto("/");
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 10000 });
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
  });

  test("canvas has aria-label in session view", async ({ page }) => {
    await openMirrorSession(page, "fit");

    const canvas = page.locator("#mirror-canvas");
    await expect(canvas).toBeVisible();
    const label = await canvas.getAttribute("aria-label");
    expect(label).toBeTruthy();
  });
});

test.describe("Session Flow - Security", () => {
  test("Authenticate opens the sheet at Security; Esc returns to the session", async ({
    page,
  }) => {
    // Redesign §4.1: the dock's Authenticate icon targets the SHEET's
    // Security section (the retired toolbar's S4 dialog now opens only
    // from the SAS gate — pinned in mirror-view-states).
    await openMirrorSession(page, "fit");
    // §4.1: the mock session connects with encryption "none" — the
    // handshake's session:fingerprint event is what flips it to established
    // (same SessionView listener the real backend drives). Emit it so the
    // block's ENCRYPTED line is what's under test, not the honest
    // "Not encrypted" fallback.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("session:fingerprint", "anger banner ability amazing amount arrive"),
    );
    await page.locator('[data-key="authenticate"]').click();

    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet).toBeVisible();
    // The Security SECTION is the active tab (its heading renders).
    await expect(sheet.locator("h2", { hasText: "Security" })).toBeVisible();
    // §4.1 fingerprint block: encryption line is present for the live session.
    await expect(sheet.locator("text=Encrypted session")).toBeVisible();
    // Six-word SAS must render verbatim, not be rechunked into 3-char pieces.
    await expect(sheet.locator("text=anger banner ability amazing amount arrive")).toBeVisible();

    // Esc closes the sheet — the session keeps running in the background.
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
    await expect(page.locator("#mirror-canvas")).toBeVisible();
  });

  test("SAS overlay opens the S4 security panel", async ({ page }) => {
    // The one surviving S4 entry: the SAS gate's "Verify now" (copy pin
    // updated with (k) — was "Open Security Panel").
    await openMirrorSession(page, "fit");
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("session:fingerprint", "anger banner ability amazing amount arrive"),
    );
    await expect(page.locator('[data-overlay="sas"]')).toBeVisible();

    await page.getByRole("button", { name: "Verify now" }).click();
    const panel = page.getByRole("heading", { name: "Security" });
    await expect(panel).toBeVisible();
    await expect(page.locator("text=anger banner ability amazing amount arrive")).toBeVisible();

    // Radix dialog closes on Escape (Esc = cancel convention app-wide).
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
  });
});

test.describe("Session Flow - Keyboard Shortcuts", () => {
  // U1 HF 12 (shortcut parity): the old tests pressed a key and asserted the
  // body was visible — vacuous. These ride the real session and assert the
  // actual contract: F11 fullscreen targets the surface root, Ctrl+W opens a
  // Radix dialog (not window.confirm), Escape cancels that dialog without
  // stopping, F11 stays out of fullscreen while it is open (a11y F3), and
  // neither chord leaks to the device as a raw key event (HF 6 modifier
  // guard).
  test("F11 fullscreen targets the surface root (dock stays reachable)", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await page.waitForSelector("#mirror-canvas");

    await page.keyboard.press("F11");
    await page.waitForFunction(
      () => {
        const fs = document.fullscreenElement;
        return (
          !!fs &&
          fs.contains(document.querySelector("#mirror-canvas")) &&
          // The dock lives inside the surface root — it must survive
          // fullscreen (redesign §1.1: controls never vanish).
          fs.querySelector('[role="toolbar"]') !== null
        );
      },
      undefined,
      { timeout: 5000 },
    );

    // HF 6: the chord was consumed by the desktop — never sent_key'd.
    const keys = await page.evaluate(() =>
      window.__TAURI_MOCK__.keys.map((k) => k.code),
    );
    expect(keys).not.toContain("F11");

    // Toggle back off.
    await page.keyboard.press("F11");
    await page.waitForFunction(() => document.fullscreenElement === null, undefined, {
      timeout: 5000,
    });
  });

  test("Ctrl+W opens the disconnect dialog; confirm stops, cancel doesn't", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit");
    await page.waitForSelector("#mirror-canvas");

    await page.keyboard.press("Control+w");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Disconnect from MOCKUSB1?");
    // Cancel is the first tabbable → Radix gives it initial focus (the
    // safe action is the one under the finger; HF-5 precedent).
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();

    // HF 6: no bare `w` was forwarded to the device mid-chord.
    const keys = await page.evaluate(() =>
      window.__TAURI_MOCK__.keys.map((k) => k.code),
    );
    expect(keys).not.toContain("KeyW");

    // Cancel: no disconnect, still in the session.
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    await expect(page.locator("#mirror-canvas")).toBeVisible();
    let stops = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session").length,
    );
    expect(stops).toBe(0);

    // Confirm: exactly one stop_session → back to the S1 surface (hint card;
    // no navigation). A real double-click (both clicks in one task, before
    // the first's await settles) must also produce exactly one —
    // disconnectingRef guards the second (appsec U1 🟡4; the old single
    // .click() never exercised it).
    await page.keyboard.press("Control+w");
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.evaluate(() => {
      const confirm = document.querySelector(
        '[role="dialog"] button.btn-primary',
      );
      if (!confirm) throw new Error("disconnect confirm button not found");
      confirm.click();
      confirm.click();
    });
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 5000 });
    stops = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session").length,
    );
    expect(stops).toBe(1);
    const stop = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session")[0],
    );
    expect(stop.args.serial).toBe("MOCKUSB1");
  });

  test("Escape closes the disconnect dialog without stopping", async ({ page }) => {
    await openMirrorSession(page, "fit");
    await page.waitForSelector("#mirror-canvas");

    await page.keyboard.press("Control+w");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();

    // Esc = cancel convention app-wide (same as the security panel): dismissal
    // must not tear the session down.
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(page.locator("#mirror-canvas")).toBeVisible();
    const stops = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session").length,
    );
    expect(stops).toBe(0);
  });
});

// CR r4 🟡2 — the S3 handshake-cancel path (pill = cancel) had ZERO coverage,
// and the fix for CR r4 🟡1 is only pinned if BOTH halves are asserted: the
// pill offers cancel before any frame, and it must NOT re-offer cancel during
// a mid-session stall-retry (S7), where `frameLive` is false but a frame HAS
// been seen this session.
test.describe("S3 connect-pill cancel (handshake phase)", () => {
  const PILL = '[role="toolbar"] [data-key="connect"]';

  test("handshake phase: pill reads 'Cancel connection' and one click issues a single user_stop", async ({
    page,
  }) => {
    // holdConnectFrom:1 pins start_raw_session open — connStatus stays
    // "connecting" and no frame ever lands, i.e. the real S3 handshake window.
    await openMirrorSession(page, "fit", { holdConnectFrom: 1 });
    await page.waitForSelector("#mirror-canvas");

    const pill = page.locator(PILL);
    await expect(pill).toHaveAttribute("aria-label", "Cancel connection");

    await pill.click();

    // Exactly ONE stop_session, scoped to this serial — no second attempt.
    const stops = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session"),
    );
    expect(stops).toHaveLength(1);
    expect(stops[0].args.serial).toBe("MOCKUSB1");

    // Cancel lands on S1 (the same terminal state as the forward_port cancel).
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
  });

  test("stall-retry window (S7) does NOT re-offer cancel — pill reads 'Session menu'", async ({
    page,
  }) => {
    // Call 1 resolves (connected), call 2+ hangs: the post-stall retry parks
    // in "connecting" exactly like S3, but a frame HAS been seen this session.
    await openMirrorSession(page, "fit", { holdConnectFrom: 2 });
    await page.waitForSelector("#mirror-canvas");
    const pill = page.locator(PILL);

    // Frame lands → frameSeen latches true for the rest of this session.
    await feedFrame(page, FRAME_W, FRAME_H);
    await expect(page.locator("[data-status-chip]")).toContainText("Live");

    // session:ended (device test 2026-10-11) bumps sessionEpoch, which
    // re-runs the connect effect and RESETS frameLive. frameSeen stays.
    // (The old path starved a 2s frame-gap watchdog — frame silence is no
    // longer treated as death; MediaProjection idles on static screens.)
    await page.evaluate(() =>
      (window as unknown as { __TAURI_MOCK__: { emit(e: string, p: unknown): void } }).__TAURI_MOCK__.emit(
        "session:ended",
        "MOCKUSB1",
      ),
    );
    await expect(page.locator("[data-status-chip]")).toContainText(/Reconnecting|Stalled/);

    // The chip says retrying; the pill must NOT offer a §3 cancel (S7 ≠ S3).
    await expect(pill).toHaveAttribute("aria-label", "Session menu");

    // A click opens the session menu rather than tearing the session down.
    await pill.click();
    const stops = await page.evaluate(
      () => window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "stop_session").length,
    );
    expect(stops).toBe(0);
  });
});
