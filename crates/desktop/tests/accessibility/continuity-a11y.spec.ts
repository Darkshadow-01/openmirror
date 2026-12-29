// Phase 2f (#68): axe-core WCAG 2.x A+AA scans for the continuity surfaces
// unlocked by the real clipboard/notification/file-transfer wiring.
import { test, expect, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import {
  installTauriMock,
  openMirrorSession,
  openSettingsSheet,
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

async function enableInSettings(page: Page, names: string[]) {
  await openSettingsSheet(page);
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("tab", { name: "Continuity" }).click();
  for (const name of names) {
    await sheet.getByRole("switch", { name }).click();
  }
  await sheet.getByRole("button", { name: "Close settings" }).click();
  await expect(sheet).toBeHidden();
}

async function openHub(page: Page) {
  await page.getByRole("button", { name: /^Continuity/ }).click();
  const hub = page.locator("#continuity-drawer");
  await hub.waitFor();
  return hub;
}

test.describe("continuity axe-core scans (#68)", () => {
  for (const theme of ["light", "dark"] as const) {
    test(`settings continuity section (${theme})`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 720 });
      await installTauriMock(page, "fit", { theme, autoConnectUsb: false });
      await page.goto("/");
      await openSettingsSheet(page);
      const sheet = page.getByRole("dialog", { name: "Settings" });
      await sheet.getByRole("tab", { name: "Continuity" }).click();
      await expectNoViolations(page, `settings continuity (${theme})`);
    });
  }

  test("continuity drawer notifications with mirrored item", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await enableInSettings(page, ["Mirror phone notifications"]);
    const hub = await openHub(page);
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("notification:received", {
        id: 11,
        appName: "Messages",
        title: "Ann",
        body: "see you soon",
        timestamp: 1700000000000,
        supportsQuickReply: true,
      }),
    );
    await expect(hub.getByText("Ann")).toBeVisible();
    await expectNoViolations(page, "continuity notifications tab");
  });

  test("continuity drawer clipboard with RAM entry and LAN tab", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await enableInSettings(page, ["Clipboard sync"]);
    const hub = await openHub(page);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "axe clipboard" }),
    );
    await expect(hub.getByText("axe clipboard")).toBeVisible();
    await expectNoViolations(page, "continuity clipboard tab");
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    await expectNoViolations(page, "continuity LAN tab");
  });

  test("transfer tray with active and completed items", async ({ page }) => {
    await openMirrorSession(page, "fit", { theme: "light" });
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transfer:update", {
        id: "axe-transfer",
        name: "report.pdf",
        size: 1000,
        transferred: 400,
        status: "transferring",
        error: null,
        path: null,
      }),
    );
    const tray = page.getByRole("complementary", { name: "File transfers" });
    await expect(tray.getByText("report.pdf")).toBeVisible();
    await expectNoViolations(page, "transfer tray");
  });
});
