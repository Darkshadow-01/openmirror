// G3 privacy settings flow (Mirror View plan §11): retention select, the
// clear-history confirmation gate (incl. Escape), the in-app privacy policy
// text, and a doc↔UI parity check against docs/Privacy_Policy.md.
import { test, expect, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { installTauriMock, openSettingsSheet } from "../support/tauri-mock";

/** Redesign §4: Settings is a modal SHEET (S10), not a route — there is no
 *  /settings?section= URL any more. Open the sheet from the dock's Settings
 *  pill and select the Privacy tab. */
async function openPrivacy(page: Page): Promise<void> {
  await openSettingsSheet(page);
  await page
    .getByRole("tab", { name: "Privacy" })
    .click();
  await expect(
    page.getByRole("heading", { name: "Privacy", level: 2 }),
  ).toBeVisible();
}

test.describe("Privacy settings (G3)", () => {
  test("retention select drives set_retention_days", async ({ page }) => {
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openPrivacy(page);

    const select = page.getByLabel("Keep session history for");
    await expect(select).toBeVisible({ timeout: 10000 });
    await expect(select).toHaveValue("30"); // default

    await select.selectOption("7");
    const calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    const set = calls.find((c) => c.cmd === "set_retention_days");
    expect(set, "set_retention_days must be invoked").toBeTruthy();
    expect(set?.args?.days).toBe(7);
  });

  test("clear session history requires confirmation and reports the count", async ({
    page,
  }) => {
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openPrivacy(page);

    const clearBtn = page.getByRole("button", { name: "Clear session history" });
    await expect(clearBtn).toBeVisible({ timeout: 10000 });

    // Cancel must not issue the destructive command. Scoped by name: the
    // settings SHEET is a dialog too (§4), so the bare role matches twice.
    await clearBtn.click();
    const dialog = page.getByRole("dialog", { name: "Clear session history?" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
    let calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    expect(
      calls.some((c) => c.cmd === "clear_session_history"),
      "cancel must not clear history",
    ).toBe(false);

    // Escape must close without clearing — dismissal must never issue the
    // destructive command.
    await clearBtn.click();
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    // The SHEET itself stays up (Radix: Escape hits the top layer only).
    await expect(
      page.getByRole("dialog", { name: "Settings" }),
    ).toBeVisible();
    calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    expect(
      calls.some((c) => c.cmd === "clear_session_history"),
      "Escape must not clear history",
    ).toBe(false);

    // Confirm → invoked, count announced via status role. Scoped to the
    // settings SHEET: the single-surface design keeps SessionView's
    // connection announcer (sr-only role=status) mounted alongside, so the
    // bare role resolves twice — the deletion count lives in this sheet.
    await clearBtn.click();
    await dialog.getByRole("button", { name: "Delete history" }).click();
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await expect(sheet.getByRole("status")).toHaveText(/Deleted \d+ sessions/);
    calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    expect(calls.some((c) => c.cmd === "clear_session_history")).toBe(true);
  });

  test("privacy policy text is shown", async ({ page }) => {
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openPrivacy(page);
    await expect(
      page.getByRole("heading", { name: "Privacy policy" }),
    ).toBeVisible({ timeout: 10000 });
    await expect(page.getByText(/no telemetry/i).first()).toBeVisible();
  });

  test("consent toggles are default-off opt-ins backed by SQLite commands", async ({
    page,
  }) => {
    // Scorecard: control-events logging + crash-reporting consent are
    // default-off, driven from this panel (SQLite single source — the
    // controlEventsLogging flag deliberately left localStorage).
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openPrivacy(page);

    const controlSwitch = page.getByRole("switch", {
      name: /Log control inputs/i,
    });
    const crashSwitch = page.getByRole("switch", { name: /Share crash reports/i });
    await expect(controlSwitch).toBeVisible({ timeout: 10000 });
    await expect(controlSwitch).toHaveAttribute("data-state", "unchecked");
    await expect(crashSwitch).toHaveAttribute("data-state", "unchecked");

    await controlSwitch.click();
    await crashSwitch.click();
    await expect(controlSwitch).toHaveAttribute("data-state", "checked");
    await expect(crashSwitch).toHaveAttribute("data-state", "checked");

    const calls = await page.evaluate(() => window.__TAURI_MOCK__.calls);
    const setControl = calls.find((c) => c.cmd === "set_control_events_logging");
    expect(setControl, "set_control_events_logging must be invoked").toBeTruthy();
    expect(setControl?.args?.enabled).toBe(true);
    const setCrash = calls.find((c) => c.cmd === "set_crash_reporting_enabled");
    expect(setCrash, "set_crash_reporting_enabled must be invoked").toBeTruthy();
    expect(setCrash?.args?.enabled).toBe(true);
    // The state is READ from the commands (SQLite), not the renderer store.
    expect(calls.some((c) => c.cmd === "get_control_events_logging")).toBe(true);
    expect(calls.some((c) => c.cmd === "get_crash_reporting_enabled")).toBe(
      true,
    );
    // The privacy flag must no longer live in localStorage.
    const persisted = await page.evaluate(
      () => localStorage.getItem("openmirror-settings") ?? "",
    );
    expect(persisted).not.toContain("controlEventsLogging");
  });

  test("in-app policy stays in sync with docs/Privacy_Policy.md", async ({
    page,
  }) => {
    await installTauriMock(page, "fit");
    await page.goto("/");
    await openPrivacy(page);
    await expect(
      page.getByRole("heading", { name: "Privacy policy" }),
    ).toBeVisible({ timeout: 10000 });

    const here = dirname(fileURLToPath(import.meta.url));
    const doc = readFileSync(
      join(here, "../../../../docs/Privacy_Policy.md"),
      "utf8",
    ).toLowerCase();
    const ui = (await page.content()).toLowerCase();

    // Key claims must appear in BOTH the canonical doc and the in-app text —
    // this is the drift guard for the acknowledged doc↔JSX duplication.
    for (const phrase of [
      "end-to-end encrypted",
      "usb and lan mirroring",
      "no log files are written",
      "no telemetry",
      // Consent disclosures (privacy reviewer 🟡4): both opt-ins must stay
      // described as default-off, and the crash consent timing disclosed.
      "off by default",
      "next launch",
    ]) {
      expect(doc, `docs/Privacy_Policy.md must mention "${phrase}"`).toContain(
        phrase,
      );
      expect(ui, `in-app policy must mention "${phrase}"`).toContain(phrase);
    }
  });
});
