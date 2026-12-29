// Phase 2d/2f/3 (#66/#68/#70): capability flags are truthful and continuity
// listeners attach for every wired backend channel.
import { test, expect } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  openSessionMenu,
  openSettingsSheet,
  readPersistedSettings,
  verifySas,
  waitForSessionPage,
} from "../support/tauri-mock";

async function setRangeValue(
  page: import("@playwright/test").Page,
  selector: string,
  value: string,
) {
  await page.locator(selector).evaluate((el, next) => {
    const input = el as HTMLInputElement;
    const setter = Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )?.set;
    setter?.call(input, next);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }, value);
}
test.describe("LAN continuity capabilities (#66/#68/#70)", () => {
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
      "Audio forwarding",
    ]) {
      await expect(sheet.getByRole("switch", { name })).toBeEnabled();
    }
    expect(pageErrors).toEqual([]);
  });

  test("audio capability off keeps audio controls honestly disabled", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { audio: false },
    });
    await openSettingsSheet(page);
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await sheet.getByRole("tab", { name: "Continuity" }).click();
    await expect(
      sheet.getByRole("switch", { name: "Audio forwarding" }),
    ).toBeDisabled();
    await page.keyboard.press("Escape");

    await page.locator('[data-key="continuity"]').click();
    const drawer = page.getByRole("dialog", { name: "Continuity hub" });
    await drawer.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(drawer.locator("#audio-output-device")).toBeDisabled();
    await expect(drawer.locator("#audio-vol-slider")).toBeDisabled();
    await expect(drawer.getByRole("button", { name: "Off" })).toBeDisabled();
    expect(pageErrors).toEqual([]);
  });

  test("audio forwarding, device, volume, mute and bitrate persist via settings", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await openSettingsSheet(page);
    const sheet = page.getByRole("dialog", { name: "Settings" });
    await sheet.getByRole("tab", { name: "Continuity" }).click();
    const forwarding = sheet.getByRole("switch", { name: "Audio forwarding" });
    await expect(forwarding).toBeEnabled();
    await expect(forwarding).toHaveAttribute("aria-checked", "false");
    await forwarding.click();
    await expect(forwarding).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");

    await page.locator('[data-key="continuity"]').click();
    const drawer = page.getByRole("dialog", { name: "Continuity hub" });
    await drawer.getByRole("tab", { name: "LAN & Audio" }).click();

    const device = drawer.locator("#audio-output-device");
    await expect(device).toBeEnabled();
    await expect
      .poll(async () => device.locator("option").count())
      .toBeGreaterThan(1);
    // Device enumeration is only requested once the audio capability is on.
    const listed = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.some((c) => c.cmd === "list_audio_output_devices"),
    );
    expect(listed).toBe(true);
    await device.selectOption("Mock Speakers");

    await setRangeValue(page, "#audio-vol-slider", "55");
    await expect(drawer.locator("#audio-vol-slider")).toHaveValue("55");
    await setRangeValue(page, "#bitrate-slider", "8");
    await expect(drawer.locator("#bitrate-slider")).toHaveValue("8");
    await drawer.getByRole("button", { name: "55%" }).click();
    await expect(drawer.getByRole("button", { name: "Unmute" })).toBeVisible();

    const writes = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "set_app_setting")
        .map((c) => c.args),
    );
    expect(writes).toContainEqual({
      key: "audio_forwarding",
      value: JSON.stringify(true),
    });
    expect(writes).toContainEqual({
      key: "audio_output_device",
      value: JSON.stringify("Mock Speakers"),
    });
    expect(writes).toContainEqual({
      key: "audio_volume",
      value: JSON.stringify(55),
    });
    expect(writes).toContainEqual({
      key: "max_bitrate_kbps",
      value: JSON.stringify(8000),
    });
    expect(writes).toContainEqual({
      key: "audio_muted",
      value: JSON.stringify(true),
    });

    const stored = await readPersistedSettings(page);
    expect(stored.audioForwarding).toBe(true);
    expect(stored.audioMuted).toBe(true);
    expect(stored.audioVolume).toBe(55);
    expect(stored.audioOutputDevice).toBe("Mock Speakers");
    expect(stored.maxBitrateKbps).toBe(8000);

    // Fresh load hydrates the SQLite-backed audio values from get_app_settings.
    await page.goto("/");
    await waitForSessionPage(page);
    await openSettingsSheet(page);
    const reloadedSheet = page.getByRole("dialog", { name: "Settings" });
    await reloadedSheet.getByRole("tab", { name: "Continuity" }).click();
    await expect(
      reloadedSheet.getByRole("switch", { name: "Audio forwarding" }),
    ).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");

    await page.locator('[data-key="continuity"]').click();
    const reloadedDrawer = page.getByRole("dialog", { name: "Continuity hub" });
    await reloadedDrawer.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(reloadedDrawer.locator("#audio-output-device")).toHaveValue(
      "Mock Speakers",
    );
    await expect(reloadedDrawer.getByRole("button", { name: "Unmute" })).toBeVisible();
    await expect(reloadedDrawer.locator("#bitrate-slider")).toHaveValue("8");
    expect(pageErrors).toEqual([]);
  });

  test("persisted unavailable audio device is shown and resets to system default", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      audioOutputDevice: "Gone Speaker",
    });
    await page.locator('[data-key="continuity"]').click();
    const drawer = page.getByRole("dialog", { name: "Continuity hub" });
    await drawer.getByRole("tab", { name: "LAN & Audio" }).click();
    const device = drawer.locator("#audio-output-device");
    await expect(device).toHaveValue("Gone Speaker");
    await expect(device.locator("option:checked")).toContainText("(unavailable)");
    await device.selectOption("");
    await expect
      .poll(async () => (await readPersistedSettings(page)).audioOutputDevice)
      .toBe("");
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

  test("handoff events update the session transport badge and continuity state truthfully", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    await openSessionMenu(page);
    const menu = page.getByRole("dialog", { name: "Session menu" });
    await expect(menu.getByText("USB", { exact: true })).toBeVisible();

    // USB reconnect while on LAN: probing USB keeps LAN as the live carrier.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "promoting_usb",
      }),
    );
    await expect(menu.getByText("LAN", { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");

    await page.locator('[data-key="continuity"]').click();
    const hub = page.getByRole("dialog", { name: "Continuity hub" });
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hub.getByText("Promoting to USB…")).toBeVisible();

    // Failed promotion returns to the still-live LAN leg.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "lan_fallback",
      }),
    );
    await expect(hub.getByText("Wi-Fi LAN fallback active")).toBeVisible();

    // Successful promotion reports USB truthfully in both UI surfaces.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "usb",
        handoff: "usb_active",
      }),
    );
    await expect(hub.getByText("USB active (low latency)")).toBeVisible();
    await page.keyboard.press("Escape");
    await openSessionMenu(page);
    await expect(menu.getByText("USB", { exact: true })).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("USB replug promotion records fresh SAS and clears stale verification", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    await verifySas(page);
    await expect(page.locator('[data-overlay="sas"]')).toHaveCount(0);

    // USB unplug -> LAN fallback keeps the session tied to the USB serial.
    const pollsAfterUnplug = await page.evaluate(() => {
      window.__TAURI_MOCK__.setUsbAttached(false);
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "lan_fallback",
      });
      return window.__TAURI_MOCK__.calls.filter(
        (c) => c.cmd === "list_devices",
      ).length;
    });
    // Wait until discovery has observed the unplug (two polls) before replug.
    await page.waitForFunction(
      (n) =>
        window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "list_devices")
          .length >= n + 2,
      pollsAfterUnplug,
    );
    await page.evaluate(() => window.__TAURI_MOCK__.setUsbAttached(true));
    await page.waitForFunction(
      () =>
        window.__TAURI_MOCK__.calls.filter(
          (c) => c.cmd === "start_raw_session",
        ).length >= 2,
    );

    // Real backend event order: promoting_usb -> fresh USB SAS -> usb_active.
    await page.evaluate(() => {
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "promoting_usb",
      });
      window.__TAURI_MOCK__.emit(
        "session:fingerprint",
        "fresh words replace stale code here",
      );
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "usb",
        handoff: "usb_active",
      });
    });

    // The promoted USB leg must require fresh verification and show its SAS.
    await expect(page.locator('[data-overlay="sas"]')).toBeVisible();
    await page.getByRole("button", { name: "Verify now" }).click();
    await expect(
      page.getByText("fresh words replace stale code here"),
    ).toBeVisible();
    await expect(page.getByText("ABCD EFGH IJKL MNOP")).toHaveCount(0);
    await expect(
      page.getByRole("button", { name: "I've verified this code" }),
    ).toBeVisible();
    await page.keyboard.press("Escape");

    await openSessionMenu(page);
    const menu = page.getByRole("dialog", { name: "Session menu" });
    await expect(menu.getByText("USB", { exact: true })).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("stale transport:handoff for another serial is ignored by the active session and continuity store", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "MOCKUSB1",
        transport: "lan",
        handoff: "lan_fallback",
      }),
    );
    await openSessionMenu(page);
    const menu = page.getByRole("dialog", { name: "Session menu" });
    await expect(menu.getByText("LAN", { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.locator('[data-key="continuity"]').click();
    const hub = page.getByRole("dialog", { name: "Continuity hub" });
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hub.getByText("Wi-Fi LAN fallback active")).toBeVisible();
    await page.keyboard.press("Escape");

    // Stale handoffs for another serial (including idle) must not change the
    // live session transport, disconnect it, or overwrite continuity state.
    await page.evaluate(() => {
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "DEADBEEF",
        transport: "usb",
        handoff: "usb_active",
      });
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "DEADBEEF",
        transport: "lan",
        handoff: "idle",
      });
    });
    await expect(page.locator("#mirror-canvas")).toBeVisible();
    await openSessionMenu(page);
    const menuAfter = page.getByRole("dialog", { name: "Session menu" });
    await expect(menuAfter.getByText("LAN", { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.locator('[data-key="continuity"]').click();
    const hubAfter = page.getByRole("dialog", { name: "Continuity hub" });
    await hubAfter.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hubAfter.getByText("Wi-Fi LAN fallback active")).toBeVisible();
    await expect(hubAfter.getByText("USB active (low latency)")).toHaveCount(0);
    expect(pageErrors).toEqual([]);
  });

  test("startup transport:handoff with no active session does not create or mutate a session", async ({
    page,
  }) => {
    const pageErrors: Error[] = [];
    page.on("pageerror", (e) => pageErrors.push(e));
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", {
      noDevices: true,
      autoConnectUsb: false,
    });
    await page.goto("/");
    await page.waitForFunction(
      () => (window.__TAURI_MOCK__.listeners["transport:handoff"]?.length ?? 0) === 1,
    );
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transport:handoff", {
        serial: "GHOST",
        transport: "lan",
        handoff: "lan_fallback",
      }),
    );
    // The continuity listener handled the event (truthful handoff state) …
    await page.locator('[data-key="continuity"]').click();
    const hub = page.getByRole("dialog", { name: "Continuity hub" });
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hub.getByText("Wi-Fi LAN fallback active")).toBeVisible();
    await page.keyboard.press("Escape");
    // … but no active session was created or mutated.
    await expect(page.locator("#mirror-canvas")).toHaveCount(0);
    await expect(page.locator("[data-hint]")).toBeVisible();
    const sessionCommands = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter((c) =>
        ["start_raw_session", "forward_port", "pair_lan_device"].includes(c.cmd),
      ),
    );
    expect(sessionCommands).toEqual([]);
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
