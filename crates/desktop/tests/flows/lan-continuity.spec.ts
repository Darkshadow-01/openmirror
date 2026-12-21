// Phase 2d/2f (#66/#68): capability flags are truthful and continuity listeners
// attach for every wired backend channel.
import { test, expect } from "@playwright/test";
import { openMirrorSession, openSettingsSheet } from "../support/tauri-mock";

test.describe("LAN continuity capabilities (#66/#68)", () => {
  test("default capabilities attach all continuity listeners and unlock wired switches", async ({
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
      transfer: window.__TAURI_MOCK__.listeners["transfer:update"]?.length ?? 0,
    }));
    expect(listeners).toEqual({
      handoff: 1,
      clipboard: 1,
      notification: 1,
      transfer: 1,
    });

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
    for (const name of [
      "Auto-connect over Wi-Fi LAN",
      "Seamless USB ↔ LAN fallback",
      "Clipboard sync",
      "Mirror phone notifications",
      "Drag-and-drop file transfer",
    ]) {
      await expect(sheet.getByRole("switch", { name })).toBeEnabled();
    }
    await expect(sheet.getByRole("switch", { name: "Audio forwarding" })).toBeDisabled();
    expect(pageErrors).toEqual([]);
  });

  test("disabled capability flags register no listeners", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: {
        clipboard_sync: false,
        notifications: false,
        file_transfer: false,
      },
    });
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    const listeners = await page.evaluate(() => ({
      handoff: window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0,
      clipboard: window.__TAURI_MOCK__.listeners["clipboard:remote"]?.length ?? 0,
      notification: window.__TAURI_MOCK__.listeners["notification:received"]?.length ?? 0,
      transfer: window.__TAURI_MOCK__.listeners["transfer:update"]?.length ?? 0,
    }));
    expect(listeners).toEqual({
      handoff: 1,
      clipboard: 0,
      notification: 0,
      transfer: 0,
    });
    expect(pageErrors).toEqual([]);
  });

  test("listeners accept remote clipboard and notification payload contracts", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.waitForFunction(
      () =>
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
