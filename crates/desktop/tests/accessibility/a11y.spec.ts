// Accessibility tests for the OpenMirror desktop frontend — P4 rebuild,
// updated for the redesign (§1 single surface, §1.1 permanent dock).
// Run with: npx playwright test tests/accessibility/
//
// This suite runs REAL axe-core scans (WCAG 2.x A+AA tags) in both themes,
// scans the promoted Radix dialogs (settings sheet, S4, confirm dialogs),
// and asserts the P4 keyboard fixes directly:
//   1. canvas is focusable but not a keyboard trap (Tab/Escape reserved)
//   3. light-theme contrast (axe color-contrast rule)
//   2. dock focus ring + roving tabindex (one tab stop, arrows move)
//   4. named icon controls + Radix dialog promotion (role/name on dialogs)
//   5. this file — the real axe suite itself.

import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import {
  installTauriMock,
  openMirrorSession,
  openConnectPopover,
  openSettingsSheet,
  feedFrame,
  idleStreaming,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

const WCAG_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"];

async function expectNoViolations(page: Page, where: string): Promise<void> {
  const results = await new AxeBuilder({ page }).withTags(WCAG_TAGS).analyze();
  const found = results.violations.map(
    (v) =>
      `${v.id} (${v.impact ?? "unknown"}) x${v.nodes.length}: ${v.help}\n    ${v.nodes
        .slice(0, 5)
        .map((n) => n.target.join(" "))
        .join("\n    ")}`,
  );
  expect(found, `axe violations on ${where}`).toEqual([]);
}

/** Park on the S1 surface with the CONNECT POPOVER open and the discovered
 *  USB device card rendered (the rich-contrast surface the old /dashboard
 *  scan covered). autoConnectUsb:false keeps auto-connect from swapping to
 *  the session mid-scan; the popover is opened by a real pill click. */
async function parkWithPopover(page: Page): Promise<void> {
  await openConnectPopover(page);
  await expect(page.locator("text=MOCKUSB1").first()).toBeVisible({ timeout: 10000 });
}

// ── 6. Real axe scans ───────────────────────────────────────────────────────

test.describe("axe-core scans (WCAG 2.x A + AA)", () => {
  test("connect popover (device card), light theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "light", autoConnectUsb: false });
    await page.goto("/");
    await parkWithPopover(page);
    await expectNoViolations(page, "connect popover (light)");
  });

  test("connect popover (device card), dark theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "dark", autoConnectUsb: false });
    await page.goto("/");
    await parkWithPopover(page);
    await expectNoViolations(page, "connect popover (dark)");
  });

  test("settings sheet, light theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "light", autoConnectUsb: false });
    await page.goto("/");
    await openSettingsSheet(page);
    await expectNoViolations(page, "settings sheet (light)");
  });

  test("settings sheet security section, light theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    // Authenticate targets the Security SECTION (§4.1) — with a live session
    // the fingerprint block renders its encryption line. openMirrorSession
    // installs the mock itself; a preceding installTauriMock + goto (the old
    // shape) seeded autoConnectUsb:false FIRST, and the second install's
    // localStorage guard keeps that seed → no session → canvas timeout.
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.locator('[data-key="authenticate"]').click();
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet.locator("h2", { hasText: "Security" })).toBeVisible();
    await expectNoViolations(page, "settings sheet security (light)");
  });

  test("settings sheet security section, dark theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await openMirrorSession(page, "fit", { theme: "dark" });
    await page.locator('[data-key="authenticate"]').click();
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet.locator("h2", { hasText: "Security" })).toBeVisible();
    await expectNoViolations(page, "settings sheet security (dark)");
  });

  test("settings sheet privacy section, light theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "light", autoConnectUsb: false });
    await page.goto("/");
    await openSettingsSheet(page);
    await page.getByRole("tab", { name: "Privacy" }).click();
    await expect(page.getByLabel("Keep session history for")).toBeVisible({ timeout: 10000 });
    await expectNoViolations(page, "settings sheet privacy (light)");
  });

  test("settings sheet privacy section, dark theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "dark", autoConnectUsb: false });
    await page.goto("/");
    await openSettingsSheet(page);
    await page.getByRole("tab", { name: "Privacy" }).click();
    await expect(page.getByLabel("Keep session history for")).toBeVisible({ timeout: 10000 });
    await expectNoViolations(page, "settings sheet privacy (dark)");
  });

  test("clear-history confirm dialog open, light theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "light", autoConnectUsb: false });
    await page.goto("/");
    await openSettingsSheet(page);
    await page.getByRole("tab", { name: "Privacy" }).click();
    await page.getByRole("button", { name: "Clear session history" }).click();
    await expect(page.getByRole("dialog", { name: /clear/i })).toBeVisible();
    await expectNoViolations(page, "clear-history dialog (light)");
  });

  test("clear-history confirm dialog open, dark theme", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { theme: "dark", autoConnectUsb: false });
    await page.goto("/");
    await openSettingsSheet(page);
    await page.getByRole("tab", { name: "Privacy" }).click();
    await page.getByRole("button", { name: "Clear session history" }).click();
    await expect(page.getByRole("dialog", { name: /clear/i })).toBeVisible();
    await expectNoViolations(page, "clear-history dialog (dark)");
  });

  test("session view, light theme", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { theme: "light" });
    await feedFrame(page, FRAME_W, FRAME_H);
    await expectNoViolations(page, "session view (light)");
    expect(pageErrors).toEqual([]);
  });

  test("session view, dark theme", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { theme: "dark" });
    await feedFrame(page, FRAME_W, FRAME_H);
    await expectNoViolations(page, "session view (dark)");
    expect(pageErrors).toEqual([]);
  });

  test("session menu popover, light theme", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.locator('[data-key="connect"]').click();
    await expect(
      page.locator('[role="dialog"][aria-label="Session menu"]'),
    ).toBeVisible();
    await expectNoViolations(page, "session menu (light)");
  });

  test("security panel dialog (S4 via SAS gate), light theme", async ({ page }) => {
    // The S4 dialog now opens from the SAS overlay's "Verify now" button
    // (redesign §2: the dock's Authenticate targets the sheet instead).
    // Copy pin updated with (k) — "Open Security Panel" was jargon-y Title
    // Case; the action is now sentence-cased and names what it does.
    await openMirrorSession(page, "fit", { theme: "light", requireSas: true });
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("session:fingerprint", "ABCD EFGH IJKL MNOP"),
    );
    await page.getByRole("button", { name: "Verify now" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Security");
    await expectNoViolations(page, "security panel dialog (light)");
  });

  test("auto-pause overlay, light theme", async ({ page }) => {
    // G4: the paused state is a new surface — it must be announced (role
    // status), name its action, and carry no axe violations. The clock must
    // keep TICKING after install: axe's in-page analyze() uses timers, so a
    // pauseAt freeze makes it hang until the test timeout (only fastForward
    // the idle window — don't pause).
    const frozen = new Date("2026-01-01T10:00:00Z");
    await page.clock.install({ time: frozen });
    await openMirrorSession(page, "fit", { theme: "light", autoPauseMinutes: 1 });
    // The idle clock only arms on a LIVE view (hasReceivedFrame gate) —
    // feed frame 1 or the timer never starts. Sliced feeding keeps the U1
    // HF 1 frame watchdog from tripping mid-idle and tearing the timer down.
    await feedFrame(page, FRAME_W, FRAME_H);
    await idleStreaming(page, 61_000);
    const overlay = page.locator('[data-overlay="paused"]');
    await expect(overlay).toBeVisible();
    await expect(overlay).toContainText("Paused — no activity for 1 minute");
    await expect(
      page.getByRole("button", { name: "Resume now" }),
    ).toBeVisible();
    await expectNoViolations(page, "auto-pause overlay (light)");
  });
});

// ── 1. Canvas keyboard trap (WCAG 2.1.1 / 2.1.2) ───────────────────────────

test.describe("canvas keyboard (P4 blocker 1)", () => {
  test("focus can leave the canvas; Tab/Escape never reach the device", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.locator("#mirror-canvas").focus();
    expect(await page.evaluate(() => document.activeElement?.id)).toBe("mirror-canvas");

    await page.keyboard.press("Tab");
    expect(await page.evaluate(() => document.activeElement?.id)).not.toBe("mirror-canvas");

    // Tab is reserved for the UI — never forwarded as a device key.
    let keys = await page.evaluate(() => window.__TAURI_MOCK__.keys.map((k) => k.code));
    expect(keys).not.toContain("Tab");

    // Escape likewise (release key, not a device key).
    await page.locator("#mirror-canvas").focus();
    await page.keyboard.press("Escape");
    keys = await page.evaluate(() => window.__TAURI_MOCK__.keys.map((k) => k.code));
    expect(keys).not.toContain("Escape");
  });

  test("ordinary keys still forward to the device", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.locator("#mirror-canvas").focus();
    await page.keyboard.press("ArrowDown");
    const keys = await page.evaluate(() => window.__TAURI_MOCK__.keys.map((k) => k.code));
    expect(keys).toContain("ArrowDown");
  });
});

// ── 2. Dock focus ring + roving tabindex (P4 blocker 2) ─────────────────────

test.describe("dock keyboard (P4 blocker 2)", () => {
  test("exactly one tab stop; arrow keys move focus within the dock", async ({
    page,
  }) => {
    await openMirrorSession(page, "fit", { theme: "light" });

    const stop = page.locator('[role="toolbar"] [data-key][tabindex="0"]');
    await expect(stop).toHaveCount(1);

    await stop.focus();
    const first = await page.evaluate(() => document.activeElement?.getAttribute("data-key"));
    expect(first).toBeTruthy();

    await page.keyboard.press("ArrowRight");
    const second = await page.evaluate(() => document.activeElement?.getAttribute("data-key"));
    expect(second).not.toBe(first);
    expect(
      await page.evaluate(() => document.activeElement?.closest('[role="toolbar"]') !== null),
    ).toBe(true);

    await page.keyboard.press("Home");
    expect(await page.evaluate(() => document.activeElement?.getAttribute("data-key"))).toBe(
      await page.evaluate(() =>
        document.querySelector('[role="toolbar"] [data-key]')?.getAttribute("data-key"),
      ),
    );

    // Tab from the stop exits the dock (single tab stop — WCAG 2.4.3 order).
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(() => document.activeElement?.hasAttribute("data-key") ?? false),
    ).toBe(false);
  });

  test("the dock is permanent — no invisible focus targets after idle", async ({
    page,
  }) => {
    // The redesign DROPPED the 3s auto-hide (§1.1): the dock must stay at
    // full opacity with zero pointer activity, so keyboard focus can never
    // land on an invisible control (the old failure mode).
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.mouse.move(640, 200);
    await page.waitForTimeout(3600); // well past the old auto-hide window

    const bar = page.locator('[role="toolbar"]');
    await expect(bar).toHaveCSS("opacity", "1");
    await expect(bar).toHaveCSS("pointer-events", "auto");
  });

  test("keyboard focus is visible (WCAG 2.4.7)", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.locator("#mirror-canvas").focus();
    // Real keyboard traversal INTO the dock: the dock renders after the
    // canvas in DOM order, so Tab (not Shift+Tab) reaches it, and
    // :focus-visible applies to keyboard traversal.
    await page.keyboard.press("Tab");
    const focused = await page.evaluate(() => document.activeElement?.getAttribute("data-key"));
    expect(focused).toBeTruthy();
    const shadow = await page.evaluate(() =>
      getComputedStyle(document.activeElement as Element).boxShadow,
    );
    expect(shadow).not.toBe("none");
    expect(shadow).not.toBe("");
  });
});

// ── 4. Named icon controls ──────────────────────────────────────────────────

test.describe("accessible names (P4 blocker 4)", () => {
  test("every dock control has an accessible name", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    const unnamed = await page.$$eval(
      '[role="toolbar"] button, [role="toolbar"] input',
      (els) =>
        els
          .filter(
            (el) =>
              !(el.getAttribute("aria-label")?.trim() || el.textContent?.trim()),
          )
          .map((el) => el.outerHTML.slice(0, 160)),
    );
    expect(unnamed).toEqual([]);
  });
});
