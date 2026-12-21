// Phase 2g (#69): Playwright shim that forwards the Tauri IPC contract to the
// feature-gated `openmirror-test-bridge` process (real ContinuityState over
// loopback QUIC, real SQLite settings, real command validation), instead of
// stubbing command responses in-memory like tauri-mock.ts.

import type { Page } from "@playwright/test";

export interface RealBackendOptions {
  notificationPermission?: "granted" | "denied";
  rejectClipboardRead?: boolean;
  rejectClipboardWrite?: boolean;
}

export async function stubBrowserApis(
  page: Page,
  options: RealBackendOptions = {},
): Promise<void> {
  await page.addInitScript((opts: RealBackendOptions) => {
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
          if (opts.rejectClipboardRead) {
            throw new Error("clipboard permission denied");
          }
          return env.clipboard;
        },
        writeText: async (text: string) => {
          if (opts.rejectClipboardWrite) {
            throw new Error("clipboard permission denied");
          }
          env.clipboard = text;
        },
      },
    });
    class MockNotification {
      static permission: NotificationPermission = "default";
      static async requestPermission(): Promise<NotificationPermission> {
        const decision = opts.notificationPermission ?? "granted";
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
  }, options);
}

export async function installRealBackendShim(page: Page, url: string): Promise<void> {
  await page.addInitScript((backendUrl: string) => {
    interface ListenerRecord {
      id: number;
      handler: number;
      event: string;
    }
    const mock = {
      calls: [] as { cmd: string; args: any }[],
      listeners: {} as Record<string, ListenerRecord[]>,
      callbacks: {} as Record<number, (event: unknown) => void>,
      nextId: 1,
      lastEvent: 0,
      listenerCounts(): Record<string, number> {
        return Object.fromEntries(
          Object.entries(mock.listeners).map(([event, list]) => [event, list.length]),
        );
      },
    };
    (window as any).__REAL_BACKEND__ = { url: backendUrl, ...mock, mock };

    const emitLocal = (event: string, payload: unknown) => {
      for (const rec of mock.listeners[event] || []) {
        const cb = mock.callbacks[rec.handler];
        if (cb) cb({ event, id: rec.id, payload });
      }
    };

    (window as any).__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" } },
      invoke(cmd: string, args: any = {}) {
        mock.calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") {
          const event = String(args.event ?? "");
          const rec: ListenerRecord = {
            id: mock.nextId++,
            handler: Number(args.handler ?? 0),
            event,
          };
          (mock.listeners[event] ||= []).push(rec);
          return Promise.resolve(rec.id);
        }
        if (cmd === "plugin:event|unlisten") {
          const event = String(args.event ?? "");
          const list = mock.listeners[event] || [];
          mock.listeners[event] = list.filter((l) => l.id !== args.eventId);
          return Promise.resolve(null);
        }
        return fetch(`${backendUrl}/invoke/${encodeURIComponent(cmd)}`, {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(args ?? {}),
        })
          .then((res) => res.json())
          .then((data) => {
            if (!data.ok) throw new Error(data.error ?? `${cmd} failed`);
            return data.value;
          });
      },
      transformCallback(cb: (event: unknown) => void) {
        const id = mock.nextId++;
        mock.callbacks[id] = cb;
        return id;
      },
      unregisterCallback(id: number) {
        delete mock.callbacks[id];
      },
      convertFileSrc(path: string) {
        return path;
      },
    };
    (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };

    const poll = async () => {
      // Do not advance past events before any listener exists: the bridge queues
      // the startup handoff event before React hydrates its event listeners.
      if (Object.keys(mock.listenerCounts()).length === 0) {
        window.setTimeout(() => void poll(), 60);
        return;
      }
      try {
        const res = await fetch(`${backendUrl}/events?after=${mock.lastEvent}`);
        const data = await res.json();
        for (const ev of data.events ?? []) emitLocal(ev.event, ev.payload);
        if (typeof data.next === "number") {
          mock.lastEvent = Math.max(mock.lastEvent, data.next);
        }
      } catch {
        // Bridge restarting/stopped; the next poll retries.
      }
      window.setTimeout(() => void poll(), 60);
    };
    void poll();
  }, url);
}

export async function waitForRealBackendReady(page: Page): Promise<void> {
  await page.waitForFunction(
    () => {
      const counts =
        (window as any).__REAL_BACKEND__?.listenerCounts?.() ?? {};
      return (
        counts["transport:handoff"] === 1 &&
        counts["clipboard:remote"] === 1 &&
        counts["notification:received"] === 1 &&
        counts["transfer:update"] === 1
      );
    },
    undefined,
    { timeout: 15000 },
  );
}

export async function waitForRealSession(page: Page): Promise<void> {
  await page.waitForSelector("#mirror-canvas", { state: "attached", timeout: 15000 });
  await page.waitForFunction(
    () =>
      ((window as any).__REAL_BACKEND__?.listenerCounts?.() ?? {})[
        "render:frame"
      ] === 1,
    undefined,
    { timeout: 15000 },
  );
}
