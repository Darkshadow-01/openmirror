// Phase 2f (#68): real desktop continuity flows over the Tauri mock seam —
// clipboard sync + pause/dedupe/RAM history, notification mirroring + quick
// reply, drag-drop chunked SHA-256 file transfer + TransferTray, and SQLite
// app_settings persistence across reload.
import { createHash } from "node:crypto";
import { test, expect, type Page } from "@playwright/test";
import {
  openMirrorSession,
  openSettingsSheet,
  waitForSessionPage,
} from "../support/tauri-mock";

const sha256 = (text: string) =>
  createHash("sha256").update(text, "utf8").digest("hex");

interface BrowserApiOptions {
  notificationPermission?: "granted" | "denied";
  rejectClipboardRead?: boolean;
  rejectClipboardWrite?: boolean;
}

async function stubBrowserApis(
  page: Page,
  opts: BrowserApiOptions = {},
): Promise<void> {
  await page.addInitScript((options: BrowserApiOptions) => {
    const env = {
      clipboard: "",
      permission: "default",
      notifications: [] as { title: string; body?: string }[],
    };
    (window as any).__TEST_ENV__ = env;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        readText: async () => {
          if (options.rejectClipboardRead) {
            throw new Error("clipboard permission denied");
          }
          return env.clipboard;
        },
        writeText: async (text: string) => {
          if (options.rejectClipboardWrite) {
            throw new Error("clipboard permission denied");
          }
          env.clipboard = text;
        },
      },
    });
    class MockNotification {
      static permission: NotificationPermission = "default";
      static async requestPermission(): Promise<NotificationPermission> {
        const decision = options.notificationPermission ?? "granted";
        MockNotification.permission = decision;
        env.permission = decision;
        return decision;
      }
      constructor(title: string, options?: { body?: string }) {
        env.notifications.push({ title, body: options?.body });
      }
    }
    Object.defineProperty(window, "Notification", {
      configurable: true,
      value: MockNotification,
    });
  }, opts);
}

async function setContinuitySwitch(page: Page, name: string, enabled = true) {
  await openSettingsSheet(page);
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await sheet.getByRole("tab", { name: "Continuity" }).click();
  const sw = sheet.getByRole("switch", { name });
  await expect(sw).toHaveAttribute(
    "data-state",
    enabled ? "unchecked" : "checked",
  );
  await sw.click();
  await expect(sw).toHaveAttribute(
    "data-state",
    enabled ? "checked" : "unchecked",
  );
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

test.describe("Phase 2f continuity flows (#68)", () => {
  test("clipboard sync uses encrypt channel IPC, SHA-256 dedupe, pause and RAM-only history", async ({
    page,
  }) => {
    await stubBrowserApis(page);
    const pageErrors = await openMirrorSession(page, "fit");
    await setContinuitySwitch(page, "Clipboard sync");

    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "Clipboard" }).click();
    // Persisted clipboard_paused default is true; resume first.
    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();
    await expect(
      hub.getByRole("button", { name: "Pause clipboard sync" }),
    ).toBeVisible();

    await page.evaluate(() => {
      (window as any).__TEST_ENV__.clipboard = "desktop copy";
    });
    await hub.getByRole("button", { name: "Sync clipboard" }).click();
    await expect(hub.getByText("desktop copy")).toBeVisible();

    const syncCalls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "sync_clipboard"),
    );
    expect(syncCalls).toHaveLength(1);
    expect(syncCalls[0].args).toEqual({
      text: "desktop copy",
      sha256: sha256("desktop copy"),
    });

    // Duplicate local copy is dropped before IPC by the SHA-256 guard.
    await hub.getByRole("button", { name: "Sync clipboard" }).click();
    await expect.poll(async () =>
      page.evaluate(
        () =>
          window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "sync_clipboard")
            .length,
      ),
    ).toBe(1);

    // Incoming remote payload is recorded once and written to the OS clipboard.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "from phone" }),
    );
    const entries = hub.locator("ul > li");
    await expect(entries).toHaveCount(2);
    await expect(hub.getByText("from phone")).toBeVisible();
    await expect
      .poll(() =>
        page.evaluate(() => (window as any).__TEST_ENV__.clipboard as string),
      )
      .toBe("from phone");

    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "from phone" }),
    );
    await expect(entries).toHaveCount(2);

    // Pausing drops incoming events.
    await hub.getByRole("button", { name: "Pause clipboard sync" }).click();
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "while paused" }),
    );
    await page.waitForTimeout(100);
    await expect(entries).toHaveCount(2);
    await expect(hub.getByText("while paused")).toHaveCount(0);

    await hub.getByRole("button", { name: "Resume clipboard sync" }).click();
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", { text: "after resume" }),
    );
    await expect(entries).toHaveCount(3);
    await expect
      .poll(() =>
        page.evaluate(() => (window as any).__TEST_ENV__.clipboard as string),
      )
      .toBe("after resume");

    // RAM-only: no clipboard text ever reaches SQLite app_settings.
    const stored = await page.evaluate(() =>
      JSON.stringify(window.__TAURI_MOCK__.settingsState),
    );
    for (const secret of ["desktop copy", "from phone", "while paused", "after resume"]) {
      expect(stored).not.toContain(secret);
    }
    expect(pageErrors).toEqual([]);
  });

  test("notification mirroring requests OS permission, toasts and sends quick reply", async ({
    page,
  }) => {
    await stubBrowserApis(page);
    const pageErrors = await openMirrorSession(page, "fit");
    await setContinuitySwitch(page, "Mirror phone notifications");

    const hub = await openContinuityHub(page);
    await expect(hub.getByText(/Desktop alerts:/)).toContainText("Not enabled");
    await hub.getByRole("button", { name: "Enable" }).click();
    await expect(hub.getByText(/Desktop alerts:/)).toContainText("Allowed");
    expect(
      await page.evaluate(() => (window as any).__TEST_ENV__.permission),
    ).toBe("granted");

    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("notification:received", {
        id: 7,
        appName: "Messages",
        title: "Ann",
        body: "dinner?",
        timestamp: 1700000000000,
        supportsQuickReply: true,
      }),
    );
    await expect(hub.getByText("Messages")).toBeVisible();
    await expect(hub.getByText("Ann")).toBeVisible();
    await expect(hub.getByText("dinner?")).toBeVisible();
    const native = await page.evaluate(
      () => (window as any).__TEST_ENV__.notifications,
    );
    expect(native).toEqual([{ title: "Messages: Ann", body: "dinner?" }]);

    const input = hub.getByPlaceholder("Quick reply…");
    await input.fill("on my way");
    await hub.getByRole("button", { name: "Send reply" }).click();
    await expect(input).toHaveValue("");
    const replyCalls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter(
        (c) => c.cmd === "send_notification_reply",
      ),
    );
    expect(replyCalls).toHaveLength(1);
    expect(replyCalls[0].args).toEqual({ id: 7, text: "on my way" });

    // Notification contents are volatile only.
    const stored = await page.evaluate(() =>
      JSON.stringify(window.__TAURI_MOCK__.settingsState),
    );
    expect(stored).not.toContain("dinner?");
    expect(stored).not.toContain("on my way");
    expect(pageErrors).toEqual([]);
  });

  test("drag-drop file transfer verifies SHA-256, streams progress, completes and cancels", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      holdFileTransfer: true,
    });
    await setContinuitySwitch(page, "Drag-and-drop file transfer");

    const contents = "hello transfer";
    await dropFile(page, "hello.txt", contents);
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingFileTransfers.length === 1,
    );
    const pending = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingFileTransfers[0].args,
    );
    expect(pending.fileName).toBe("hello.txt");
    expect(pending.sha256).toBe(sha256(contents));
    expect(Buffer.from(pending.dataBase64, "base64").toString("utf8")).toBe(
      contents,
    );
    const transferId = pending.transferId as string;
    expect(transferId.length).toBeGreaterThan(0);

    const tray = page.getByRole("complementary", { name: "File transfers" });
    await expect(tray.getByText("hello.txt")).toBeVisible();
    await page.evaluate(
      ([id, size]) =>
        window.__TAURI_MOCK__.emit("transfer:update", {
          id,
          name: "hello.txt",
          size,
          transferred: size / 2,
          status: "transferring",
          error: null,
          path: null,
        }),
      [transferId, Buffer.byteLength(contents)] as const,
    );
    await expect(tray.getByText("Sending 50%")).toBeVisible();
    await expect(
      tray.getByRole("progressbar", { name: "hello.txt transfer progress" }),
    ).toHaveAttribute("aria-valuenow", "50");

    await page.evaluate(
      ([id, size]) =>
        window.__TAURI_MOCK__.emit("transfer:update", {
          id,
          name: "hello.txt",
          size,
          transferred: size,
          status: "completed",
          error: null,
          path: null,
        }),
      [transferId, Buffer.byteLength(contents)] as const,
    );
    await expect(tray.getByText("Sent · SHA-256 verified")).toBeVisible();
    await expect(
      tray.getByRole("progressbar", { name: "hello.txt transfer progress" }),
    ).toHaveAttribute("aria-valuenow", "100");
    await page.evaluate(() =>
      window.__TAURI_MOCK__.pendingFileTransfers[0].resolve(),
    );

    await tray.getByRole("button", { name: "Clear finished transfers" }).click();
    await expect(tray).toBeHidden();

    // Cancel a second in-flight file between chunks.
    await dropFile(page, "cancel.bin", "abc");
    await page.waitForFunction(
      () => window.__TAURI_MOCK__.pendingFileTransfers.length === 2,
    );
    const second = await page.evaluate(
      () => window.__TAURI_MOCK__.pendingFileTransfers[1].args,
    );
    await tray.getByRole("button", { name: "Pause cancel.bin" }).click();
    await expect(tray.getByText("Paused")).toBeVisible();
    await tray.getByRole("button", { name: "Resume cancel.bin" }).click();
    await expect(tray.getByText("Queued")).toBeVisible();
    await tray.getByRole("button", { name: "Cancel cancel.bin" }).click();
    await expect(tray.getByText("Cancelled")).toBeVisible();
    const cancelCalls = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls.filter(
        (c) => c.cmd === "cancel_file_transfer",
      ),
    );
    expect(cancelCalls).toHaveLength(1);
    expect(cancelCalls[0].args).toEqual({ transferId: second.transferId });
    await page.evaluate(() =>
      window.__TAURI_MOCK__.pendingFileTransfers[1].reject(
        "transfer cancelled",
      ),
    );
    await expect(tray.getByText("Cancelled")).toBeVisible();
    await tray.getByRole("button", { name: "Clear finished transfers" }).click();

    // Incoming transfer events surface progress and final saved path.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transfer:update", {
        id: "recv-42",
        name: "from-phone.jpg",
        size: 100,
        transferred: 40,
        status: "transferring",
        error: null,
        path: null,
      }),
    );
    await expect(tray.getByText("Receiving 40%")).toBeVisible();
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("transfer:update", {
        id: "recv-42",
        name: "from-phone.jpg",
        size: 100,
        transferred: 100,
        status: "completed",
        error: null,
        path: "/home/test/Downloads/OpenMirror/from-phone.jpg",
      }),
    );
    await expect(
      tray.getByText("Saved to /home/test/Downloads/OpenMirror/from-phone.jpg"),
    ).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("continuity settings persist through SQLite app_settings across reload", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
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

    const saved = await page.evaluate(() =>
      Object.fromEntries(
        Object.entries(window.__TAURI_MOCK__.settingsState).map(([k, v]) => [
          k,
          JSON.parse(v),
        ]),
      ),
    );
    expect(saved).toMatchObject({
      auto_connect_lan: true,
      usb_fallback_to_lan: true,
      clipboard_sync: true,
      clipboard_paused: false,
      notification_mirroring: true,
      drag_drop_transfer: true,
    });
    const keys = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "set_app_setting")
        .map((c) => c.args.key),
    );
    for (const key of [
      "auto_connect_lan",
      "usb_fallback_to_lan",
      "clipboard_sync",
      "clipboard_paused",
      "notification_mirroring",
      "drag_drop_transfer",
    ]) {
      expect(keys).toContain(key);
    }

    await page.reload();
    await waitForSessionPage(page);
    await openSettingsSheet(page);
    const sheetAfter = page.getByRole("dialog", { name: "Settings" });
    await sheetAfter.getByRole("tab", { name: "Continuity" }).click();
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

  test("browser permission denials leave RAM history intact and fail honestly", async ({
    page,
  }) => {
    await stubBrowserApis(page, {
      notificationPermission: "denied",
      rejectClipboardRead: true,
      rejectClipboardWrite: true,
    });
    const pageErrors = await openMirrorSession(page, "fit");
    await setContinuitySwitch(page, "Clipboard sync");

    const hubBefore = await openContinuityHub(page);
    await hubBefore.getByRole("tab", { name: "Clipboard" }).click();
    await hubBefore.getByRole("button", { name: "Resume clipboard sync" }).click();

    // Clipboard read denied: no IPC is attempted and the user is told why.
    await hubBefore.getByRole("button", { name: "Sync clipboard" }).click();
    await expect(
      page.getByText("Allow clipboard access to read clipboard text."),
    ).toBeVisible();
    expect(
      await page.evaluate(
        () =>
          window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "sync_clipboard")
            .length,
      ),
    ).toBe(0);

    // Clipboard write denied: remote payload stays in volatile RAM history.
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("clipboard:remote", {
        text: "from phone despite denied write",
      }),
    );
    const entries = hubBefore.locator("ul > li");
    await expect(entries).toHaveCount(1);
    await expect(
      hubBefore.getByText("from phone despite denied write"),
    ).toBeVisible();
    expect(
      await page.evaluate(() => (window as any).__TEST_ENV__.clipboard),
    ).toBe("");
    const hubStored = await page.evaluate(() =>
      JSON.stringify(window.__TAURI_MOCK__.settingsState),
    );
    expect(hubStored).not.toContain("from phone despite denied write");

    // Notification permission denied: mirror entry still recorded in RAM,
    // native notification not created, status reports Blocked.
    await setContinuitySwitch(page, "Mirror phone notifications");
    const hub = await openContinuityHub(page);
    await hub.getByRole("tab", { name: "Alerts" }).click();
    await expect(hub.getByText(/Desktop alerts:/)).toContainText("Not enabled");
    await hub.getByRole("button", { name: "Enable" }).click();
    await expect(hub.getByText(/Desktop alerts:/)).toContainText("Blocked");
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("notification:received", {
        id: 8,
        appName: "Messages",
        title: "Denied",
        body: "still shown in hub",
        timestamp: 1700000000000,
        supportsQuickReply: false,
      }),
    );
    await expect(hub.getByText("still shown in hub")).toBeVisible();
    expect(
      await page.evaluate(
        () => (window as any).__TEST_ENV__.notifications.length,
      ),
    ).toBe(0);
    expect(pageErrors).toEqual([]);
  });
});
