// Phase 2d (#66): LAN capability is truthful and continuity listeners only
// attach for capabilities the backend reports as working end-to-end.
import { test, expect } from "@playwright/test";
import { openMirrorSession, openSettingsSheet } from "../support/tauri-mock";

test.describe("LAN continuity capability (#66)", () => {
  test("lan=true attaches transport:handoff only; off flags register no listeners", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    const listeners = await page.evaluate(() => ({
      handoff: window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0,
      clipboard: window.__TAURI_MOCK__.listeners["clipboard:remote"]?.length ?? 0,
      notification: window.__TAURI_MOCK__.listeners["notification:received"]?.length ?? 0,
    }));
    expect(listeners).toEqual({ handoff: 1, clipboard: 0, notification: 0 });

    // The event payload shape from the Rust contract is accepted by the hook.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "lan_fallback",
      }),
    );

    await openSettingsSheet(page);
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await sheet.getByRole("tab", { name: "Continuity" }).click();
    await expect(sheet.getByRole("switch", { name: "Auto-connect over Wi-Fi LAN" })).toBeEnabled();
    await expect(
      sheet.getByRole("switch", { name: "Seamless USB ↔ LAN fallback" }),
    ).toBeEnabled();
    for (const name of [
      "Audio forwarding",
      "Clipboard sync",
      "Mirror phone notifications",
      "Drag-and-drop file transfer",
    ]) {
      await expect(sheet.getByRole("switch", { name })).toBeDisabled();
    }
    expect(pageErrors).toEqual([]);
  });

  test("listeners attach for every capability the backend turns on", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { clipboard_sync: true, notifications: true },
    });
    await page.waitForFunction(
      () =>
        (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1 &&
        (window.__TAURI_MOCK__.listeners["clipboard:remote"]?.length ?? 0) === 1 &&
        (window.__TAURI_MOCK__.listeners["notification:received"]?.length ?? 0) === 1,
    );

    // Remote clipboard payload from Rust: { text }.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "from phone" }),
    );
    // Notification payload from Rust: camelCase fields.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("notification:received", {
        id: 7,
        appName: "Messages",
        title: "Ann",
        body: "hi",
        timestamp: 1700000000000,
        supportsQuickReply: true,
      }),
    );
    expect(pageErrors).toEqual([]);
  });
});
