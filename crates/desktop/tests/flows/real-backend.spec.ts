// Phase 2g (#69): system flows against the REAL desktop backend, not mocked
// IPC. Each test spawns the feature-gated `openmirror-test-bridge` binary
// (cargo build -p openmirror-desktop --features test-bridge --bin
// openmirror-test-bridge), which owns the real ContinuityState, SQLite
// settings DB, and a loopback QUIC fake device. Local runs skip when the binary
// is not built; the dedicated CI `real-backend` job sets
// OPENMIRROR_REQUIRE_REAL_BACKEND=1 so a missing bridge fails instead of
// silently skipping every flow.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { test, expect, type Page } from "@playwright/test";
import {
  installRealBackendShim,
  stubBrowserApis,
  waitForRealBackendReady,
  waitForRealSession,
} from "../support/real-backend";

const BRIDGE_BIN =
  process.env.OPENMIRROR_TEST_BRIDGE_BIN ??
  fileURLToPath(
    new URL("../../../../target/debug/openmirror-test-bridge", import.meta.url),
  );
const REQUIRE_BRIDGE = process.env.OPENMIRROR_REQUIRE_REAL_BACKEND === "1";

async function setRangeValue(page: Page, selector: string, value: string) {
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

interface Bridge {
  url: string;
  stop: () => void;
}

function startBridge(): Promise<Bridge> {
  const child = spawn(BRIDGE_BIN, [], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  return new Promise((resolve, reject) => {
    let out = "";
    let err = "";
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error(`bridge start timeout: ${err}`));
    }, 10_000);
    child.stderr.on("data", (chunk) => {
      err += String(chunk);
    });
    child.stdout.on("data", (chunk) => {
      out += String(chunk);
      const match = out.match(/BRIDGE_URL=(http:\/\/\S+)/);
      if (!match) return;
      clearTimeout(timer);
      resolve({
        url: match[1],
        stop: () => {
          child.kill("SIGKILL");
        },
      });
    });
    child.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`bridge exited (${code}): ${err}`));
    });
  });
}

async function bridgePost(url: string, path: string, body: unknown = {}): Promise<any> {
  const res = await fetch(`${url}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = await res.json();
  if (!data.ok) throw new Error(`${path}: ${data.error}`);
  return data.value;
}

async function bridgeGet(url: string, path: string): Promise<any> {
  const res = await fetch(`${url}${path}`);
  return res.json();
}

async function setBridgePermissions(
  url: string,
  permissions: Partial<Record<
    "clipboard" | "notifications" | "file_transfer" | "control" | "audio" | "screen",
    boolean
  >>,
) {
  await bridgePost(url, "/invoke/set_paired_device_permissions", {
    fingerprint: "0011223344556677",
    permissions: {
      clipboard: false,
      notifications: false,
      file_transfer: false,
      control: true,
      audio: false,
      screen: true,
      ...permissions,
    },
  });
}

async function openRealBackend(
  page: Page,
  url: string,
  opts: { browser?: Parameters<typeof stubBrowserApis>[1]; waitSession?: boolean } = {},
): Promise<Error[]> {
  const pageErrors: Error[] = [];
  page.on("pageerror", (e) => pageErrors.push(e));
  await page.setViewportSize({ width: 1280, height: 720 });
  await stubBrowserApis(page, opts.browser);
  await installRealBackendShim(page, url);
  await page.goto("/");
  await waitForRealBackendReady(page);
  if (opts.waitSession) await waitForRealSession(page);
  return pageErrors;
}

async function openSettingsContinuity(page: Page) {
  await page.locator('[data-key="settings"]').click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.waitFor();
  await sheet.getByRole("tab", { name: "Continuity" }).click();
  return sheet;
}

async function openSettingsDevices(page: Page) {
  await page.locator('[data-key="settings"]').click();
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.waitFor();
  await sheet.getByRole("tab", { name: "Devices" }).click();
  return sheet;
}

async function setContinuitySwitch(page: Page, name: string) {
  const sheet = await openSettingsContinuity(page);
  const sw = sheet.getByRole("switch", { name });
  await expect(sw).toHaveAttribute("data-state", "unchecked");
  await sw.click();
  await expect(sw).toHaveAttribute("data-state", "checked");
  await sheet.getByRole("button", { name: "Close settings" }).click();
  await expect(sheet).toBeHidden();
}

async function openContinuityHub(page: Page) {
  await page.getByRole("button", { name: /^Continuity/ }).click();
  const hub = page.locator("#continuity-drawer");
  await hub.waitFor();
  return hub;
}

async function dropFile(page: Page, name: string, contents: string) {
  await page.evaluate(
    ([fileName, body]) => {
      const dt = new DataTransfer();
      dt.items.add(new File([body], fileName, { type: "text/plain" }));
      const target = document.querySelector("[data-surface-overlay]")!;
      for (const type of ["dragenter", "dragover", "drop"]) {
        target.dispatchEvent(
          new DragEvent(type, {
            bubbles: true,
            cancelable: true,
            dataTransfer: dt,
          }),
        );
      }
    },
    [name, contents],
  );
}

test.describe("Phase 2g real desktop backend system flows (#69)", () => {
  let bridge: Bridge | undefined;

  test.beforeEach(async () => {
    const missing = !existsSync(BRIDGE_BIN);
    if (missing && REQUIRE_BRIDGE) {
      throw new Error(
        `OPENMIRROR_REQUIRE_REAL_BACKEND=1 but ${BRIDGE_BIN} is missing; build with: cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge`,
      );
    }
    test.skip(
      missing,
      `missing ${BRIDGE_BIN}; build with: cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge`,
    );
    bridge = await startBridge();
  });

  test.afterEach(() => {
    bridge?.stop();
    bridge = undefined;
  });

  test("real SQLite paired-device registry persists rename and history across reload", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url);
    const sheet = await openSettingsDevices(page);
    const fp = "0011223344556677";
    const row = sheet.locator(`[data-testid="paired-device-${fp}"]`);
    await expect(row.getByText("Fake Phone")).toBeVisible();
    await expect(sheet.getByText(/LAN ·/)).toBeVisible();

    await sheet.getByRole("button", { name: "Rename Fake Phone" }).click();
    const dialog = page.getByRole("dialog", { name: "Rename device" });
    await dialog.getByLabel("Nickname").fill("Studio Phone");
    await dialog.getByRole("button", { name: "Save nickname" }).click();
    await expect(dialog).toBeHidden();
    await expect
      .poll(async () => bridgePost(url, "/invoke/list_paired_devices"))
      .toMatchObject([{ fingerprint: fp, nickname: "Studio Phone", platform: "android" }]);

    // #101: per-device video settings persist through the real SQLite
    // registry, and invalid values fail closed without overwriting them.
    await sheet
      .getByRole("button", { name: "Edit video settings for Studio Phone" })
      .click();
    const prefsDialog = page.getByRole("dialog", {
      name: "Video quality for Studio Phone",
    });
    await prefsDialog.getByLabel("Max size (px)").fill("1280");
    await prefsDialog.getByLabel("Max FPS").fill("30");
    await prefsDialog.getByLabel("Bitrate (kbps)").fill("6000");
    await prefsDialog.getByRole("button", { name: "Save video settings" }).click();
    await expect(prefsDialog).toBeHidden();
    await expect
      .poll(async () => bridgePost(url, "/invoke/list_paired_devices"))
      .toMatchObject([
        {
          fingerprint: fp,
          preferred_codec: "h264",
          preferred_max_size: 1280,
          preferred_max_fps: 30,
          preferred_bitrate_kbps: 6000,
        },
      ]);

    const rejected = await fetch(`${url}/invoke/set_paired_device_prefs`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        fingerprint: fp,
        codec: "h265",
        maxSize: 1280,
        maxFps: 30,
        bitrateKbps: 500,
      }),
    }).then((res) => res.json());
    expect(rejected).toMatchObject({ ok: false });
    await expect
      .poll(async () => bridgePost(url, "/invoke/list_paired_devices"))
      .toMatchObject([{ fingerprint: fp, preferred_bitrate_kbps: 6000 }]);

    // Reload: the rename and prefs come from real SQLite, not page state.
    await page.reload();
    await waitForRealBackendReady(page);
    const sheetAfter = await openSettingsDevices(page);
    const rowAfter = sheetAfter.locator(`[data-testid="paired-device-${fp}"]`);
    await expect(rowAfter.getByText("Studio Phone")).toBeVisible();
    await expect(rowAfter.getByText("H264 · max 1280px · 30 fps · 6 Mbps")).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("real SQLite paired-device permissions default safe and persist across reload", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url);
    const fp = "0011223344556677";
    const sheet = await openSettingsDevices(page);
    const row = sheet.locator(`[data-testid="paired-device-${fp}"]`);
    await expect(row).toBeVisible();

    const switchFor = (name: string) =>
      sheet.getByRole("switch", { name: `${name} for Fake Phone` });
    await expect(switchFor("Screen")).toHaveAttribute("data-state", "checked");
    await expect(switchFor("Control")).toHaveAttribute("data-state", "checked");
    for (const name of [
      "Clipboard",
      "Notifications",
      "File transfer",
      "Audio",
    ]) {
      await expect(switchFor(name)).toHaveAttribute("data-state", "unchecked");
    }

    await switchFor("Clipboard").click();
    await expect(switchFor("Clipboard")).toHaveAttribute("data-state", "checked");
    await expect
      .poll(async () => bridgePost(url, "/invoke/list_paired_devices"))
      .toMatchObject([
        {
          fingerprint: fp,
          permissions: {
            clipboard: true,
            notifications: false,
            file_transfer: false,
            control: true,
            audio: false,
            screen: true,
          },
        },
      ]);

    // Reload: switches come from SQLite (device_permissions), not page state.
    await page.reload();
    await waitForRealBackendReady(page);
    const sheetAfter = await openSettingsDevices(page);
    await expect(
      sheetAfter.getByRole("switch", { name: "Clipboard for Fake Phone" }),
    ).toHaveAttribute("data-state", "checked");
    await expect(
      sheetAfter.getByRole("switch", { name: "Audio for Fake Phone" }),
    ).toHaveAttribute("data-state", "unchecked");
    expect(pageErrors).toEqual([]);
  });

  test("real SQLite settings persist across reload through the desktop IPC contract", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url);

    const sheet = await openSettingsContinuity(page);
    for (const name of [
      "Auto-connect over Wi-Fi LAN",
      "Seamless USB ↔ LAN fallback",
      "Clipboard sync",
      "Mirror phone notifications",
      "Drag-and-drop file transfer",
    ]) {
      const sw = sheet.getByRole("switch", { name });
      await sw.click();
      await expect(sw).toHaveAttribute("data-state", "checked");
    }
    await sheet.getByRole("button", { name: "Close settings" }).click();

    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();
    await expect(
      hub.getByRole("button", { name: "Pause clipboard sync" }),
    ).toBeVisible();

    // The writes landed in the real SQLite app_settings table.
    await expect
      .poll(async () => bridgePost(url, "/invoke/get_app_settings"))
      .toMatchObject({
        auto_connect_lan: true,
        usb_fallback_to_lan: true,
        clipboard_sync: true,
        clipboard_paused: false,
        notification_mirroring: true,
        drag_drop_transfer: true,
      });

    // Reload: no mock/sessionStorage seed — settings hydrate from SQLite.
    await page.reload();
    await waitForRealBackendReady(page);
    const sheetAfter = await openSettingsContinuity(page);
    for (const name of [
      "Auto-connect over Wi-Fi LAN",
      "Seamless USB ↔ LAN fallback",
      "Clipboard sync",
      "Mirror phone notifications",
      "Drag-and-drop file transfer",
    ]) {
      await expect(
        sheetAfter.getByRole("switch", { name }),
      ).toHaveAttribute("data-state", "checked");
    }
    await sheetAfter.getByRole("button", { name: "Close settings" }).click();
    const hubAfter = await openContinuityHub(page);
    await hubAfter.getByRole("tab", { name: "Clipboard" }).click();
    await expect(
      hubAfter.getByRole("button", { name: "Pause clipboard sync" }),
    ).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("loopback QUIC device events, clipboard, quick reply, file transfer and unplug flow through the UI", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url, { waitSession: true });
    await setBridgePermissions(url, {
      clipboard: true,
      notifications: true,
      file_transfer: true,
    });
    for (const name of [
      "Clipboard sync",
      "Mirror phone notifications",
      "Drag-and-drop file transfer",
    ]) {
      await setContinuitySwitch(page, name);
    }

    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();

    // Desktop -> phone over real send_clipboard + loopback QUIC.
    await page.evaluate(() => {
      (window as any).__TEST_ENV__.clipboard = "desktop to phone";
    });
    await hub.getByRole("button", { name: "Sync clipboard" }).click();
    await expect
      .poll(async () => (await bridgeGet(url, "/device/received")).value.clipboard)
      .toContain("desktop to phone");
    const entries = hub.locator("ul > li");
    await expect(entries).toHaveCount(1);

    // Phone -> desktop clipboard; duplicate payload dropped by the runtime.
    await bridgePost(url, "/device/clipboard", { text: "from real device" });
    await expect(hub.getByText("from real device")).toBeVisible();
    await expect(entries).toHaveCount(2);
    await expect
      .poll(() =>
        page.evaluate(() => (window as any).__TEST_ENV__.clipboard as string),
      )
      .toBe("from real device");
    await bridgePost(url, "/device/clipboard", { text: "from real device" });
    await page.waitForTimeout(300);
    await expect(entries).toHaveCount(2);

    // Notification + quick reply over the real notification channel.
    await hub.getByRole("tab", { name: "Alerts" }).click();
    await hub.getByRole("button", { name: "Enable" }).click();
    await bridgePost(url, "/device/notification", {
      id: 7,
      appName: "Messages",
      title: "Ann",
      body: "dinner?",
      timestamp: 1700000000000,
      supportsQuickReply: true,
    });
    await expect(hub.getByText("dinner?", { exact: true })).toBeVisible();
    expect(
      await page.evaluate(() => (window as any).__TEST_ENV__.notifications),
    ).toEqual([{ title: "Messages: Ann", body: "dinner?" }]);
    const input = hub.getByPlaceholder("Quick reply…");
    await input.fill("on my way");
    await hub.getByRole("button", { name: "Send reply" }).click();
    await expect
      .poll(async () => (await bridgeGet(url, "/device/received")).value.replies)
      .toContainEqual({ id: 7, text: "on my way" });

    // Drag-drop file: real send_file validates/hashes, streams chunks over
    // QUIC, and the UI completes from the runtime's transfer:update event.
    const contents = "hello real backend";
    const sha256 = createHash("sha256").update(contents, "utf8").digest("hex");
    await dropFile(page, "real.txt", contents);
    const tray = page.getByRole("complementary", { name: "File transfers" });
    await expect(tray.getByText("Sent · SHA-256 verified")).toBeVisible({
      timeout: 15000,
    });
    const received = await expect
      .poll(async () => (await bridgeGet(url, "/device/received")).value.files)
      .toEqual(
        expect.arrayContaining([
          expect.objectContaining({
            fileName: "real.txt",
            size: Buffer.byteLength(contents),
            dataBase64: Buffer.from(contents, "utf8").toString("base64"),
          }),
        ]),
      );
    void received;
    expect(sha256).toHaveLength(64);

    // Unplug fake device mid-session: the real runtime emits
    // transport:handoff idle and the UI moves from LAN fallback to waiting.
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hub.getByText("Wi-Fi LAN fallback active")).toBeVisible();
    await bridgePost(url, "/device/disconnect");
    await expect(hub.getByText("Waiting for device")).toBeVisible({
      timeout: 5000,
    });
    await expect
      .poll(async () => {
        const data = await bridgeGet(url, "/events?after=0");
        return data.events.some(
          (ev: any) =>
            ev.event === "transport:handoff" && ev.payload?.handoff === "idle",
        );
      })
      .toBe(true);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    await page.evaluate(() => {
      (window as any).__TEST_ENV__.clipboard = "after unplug";
    });
    await hub.getByRole("button", { name: "Sync clipboard" }).click();
    await expect(page.getByText("LAN session is not running")).toBeVisible({
      timeout: 5000,
    });
    expect(pageErrors).toEqual([]);
  });

  test("clipboard permission denial surfaces honestly and keeps RAM-only remote history", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url, {
      browser: { rejectClipboardRead: true, rejectClipboardWrite: true },
      waitSession: true,
    });
    await setBridgePermissions(url, { clipboard: true });
    await setContinuitySwitch(page, "Clipboard sync");

    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();

    // Local -> phone is blocked by browser clipboard read denial; no IPC sync.
    await page.evaluate(() => {
      (window as any).__TEST_ENV__.clipboard = "blocked local";
    });
    await hub.getByRole("button", { name: "Sync clipboard" }).click();
    await expect(
      page.getByText("Allow clipboard access to read clipboard text."),
    ).toBeVisible({ timeout: 5000 });
    const received = await bridgeGet(url, "/device/received");
    expect(received.value.clipboard).toEqual([]);

    // Phone -> desktop still records the volatile entry even when the OS
    // clipboard write is denied; the failure is surfaced, not hidden.
    await bridgePost(url, "/device/clipboard", { text: "remote while denied" });
    await expect(hub.getByText("remote while denied")).toBeVisible();
    await expect(
      hub.getByRole("button", { name: /^Copy/ }).first(),
    ).toBeVisible();
    await hub.getByRole("button", { name: /^Copy/ }).first().click();
    await expect(page.getByText("Could not write to clipboard")).toBeVisible({
      timeout: 5000,
    });
    await expect(hub.locator("ul > li")).toHaveCount(1);
    expect(pageErrors).toEqual([]);
  });

  test("audio forwarding, volume, mute and bitrate persist in real SQLite across reload", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url);
    await setContinuitySwitch(page, "Audio forwarding");

    const devices = await bridgePost(url, "/invoke/list_audio_output_devices");
    expect(Array.isArray(devices)).toBe(true);

    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "LAN & Audio" }).click();
    const device = hub.locator("#audio-output-device");
    await expect(device).toBeVisible();
    await expect(device).toBeEnabled();
    await expect(hub.locator("#audio-vol-slider")).toBeEnabled();
    await setRangeValue(page, "#audio-vol-slider", "55");
    await expect(hub.locator("#audio-vol-slider")).toHaveValue("55");
    await setRangeValue(page, "#bitrate-slider", "8");
    await expect(hub.locator("#bitrate-slider")).toHaveValue("8");
    await hub.getByRole("button", { name: "55%" }).click();
    await expect(hub.getByRole("button", { name: "Unmute" })).toBeVisible();

    await expect
      .poll(async () => bridgePost(url, "/invoke/get_app_settings"))
      .toMatchObject({
        audio_forwarding: true,
        audio_muted: true,
        audio_volume: 55,
        max_bitrate_kbps: 8000,
      });

    await page.reload();
    await waitForRealBackendReady(page);
    const sheet = await openSettingsContinuity(page);
    await expect(
      sheet.getByRole("switch", { name: "Audio forwarding" }),
    ).toHaveAttribute("data-state", "checked");
    await sheet.getByRole("button", { name: "Close settings" }).click();

    const hubAfter = await openContinuityHub(page);
    await hubAfter.getByRole("tab", { name: "LAN & Audio" }).click();
    await expect(hubAfter.getByRole("button", { name: "Unmute" })).toBeVisible();
    await expect(hubAfter.locator("#bitrate-slider")).toHaveValue("8");
    await hubAfter.getByRole("button", { name: "Unmute" }).click();
    await expect(hubAfter.locator("#audio-vol-slider")).toHaveValue("55");

    // Unknown output devices are rejected fail-closed and leave SQLite unchanged.
    await expect(
      bridgePost(url, "/invoke/set_app_setting", {
        key: "audio_output_device",
        value: JSON.stringify("OpenMirror Test Output"),
      }),
    ).rejects.toThrow("/invoke/set_app_setting");
    const afterReject = await bridgePost(url, "/invoke/get_app_settings");
    expect(afterReject.audio_output_device).toBe("");
    expect(pageErrors).toEqual([]);
  });

  test("multi-chunk drag-drop file transfer streams and verifies over loopback QUIC", async ({
    page,
  }) => {
    const url = bridge!.url;
    const pageErrors = await openRealBackend(page, url, { waitSession: true });
    await setBridgePermissions(url, { file_transfer: true });
    await setContinuitySwitch(page, "Drag-and-drop file transfer");

    const contents = "openmirror-multichunk-".repeat(13_000);
    expect(Buffer.byteLength(contents)).toBeGreaterThan(256 * 1024);
    await dropFile(page, "large.txt", contents);
    const tray = page.getByRole("complementary", { name: "File transfers" });
    await expect(tray.getByText("Sent · SHA-256 verified")).toBeVisible({
      timeout: 20000,
    });
    await expect
      .poll(async () => (await bridgeGet(url, "/device/received")).value.files)
      .toEqual(
        expect.arrayContaining([
          expect.objectContaining({
            fileName: "large.txt",
            size: Buffer.byteLength(contents),
            dataBase64: Buffer.from(contents, "utf8").toString("base64"),
          }),
        ]),
      );
    expect(pageErrors).toEqual([]);
  });
});
