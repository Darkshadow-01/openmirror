// Zero-app-seam Tauri v2 mock (Mirror View D3).
//
// Stubs `window.__TAURI_INTERNALS__` via addInitScript BEFORE any app script
// runs, so the real Dashboard → connect → SessionView flow works unmodified:
//   - invoke(): full call log + canned responses per command
//   - transformCallback(): id → callback registry. @tauri-apps/api/event.js
//     routes events through invoke("plugin:event|listen", {event, handler}),
//     so the test fake-emits render:frame through the exact registered handlers.
//
// Also seeds localStorage["openmirror-settings"] (zustand persist shape) before
// the app boots — only when absent, so a later load keeps a mode the test cycled.

import type { Page } from "@playwright/test";

export type ScaleMode = "fit" | "native" | "integer";

/** D6 additive seed options — omitted by every existing call site, so those
 * seeds (requireSasVerification:false + defaultScaleMode) are unchanged. */
export interface MockSeed {
  theme?: "light" | "dark" | "system";
  requireSas?: boolean;
  /** Reject start_raw_session so connStatus sticks in its retry loop. */
  failConnect?: boolean;
  /** Platform of the discovered device (default: the android USB MOCKUSB1).
   *  "ios" seeds the app's list_ios_devices discovery path instead. */
  platform?: "android" | "ios";
}

/** Portrait frame tests feed: in native mode the frame is 540×960 CSS px. */
export const FRAME_W = 540;
export const FRAME_H = 960;
/** String(540 / 960) — how SessionView serializes --frame-ratio. */
export const PORTRAIT_RATIO = String(FRAME_W / FRAME_H);
export const LANDSCAPE_RATIO = String(FRAME_H / FRAME_W);

export interface RecordedTouch {
  action: string;
  x: number;
  y: number;
  pointer_id: number;
  width: number;
  height: number;
  frame_w: number;
  frame_h: number;
}

export interface TauriMockApi {
  calls: { cmd: string; args: any }[];
  touches: RecordedTouch[];
  keys: any[];
  scrolls: any[];
  listeners: Record<string, { id: number; handler: number }[]>;
  emit(event: string, payload: unknown): void;
  feedFrame(width: number, height: number): void;
}

declare global {
  interface Window {
    __TAURI_MOCK__: TauriMockApi;
  }
}

export interface FrameMetrics {
  scale: string;
  ratio: string;
  frameW: number;
  frameH: number;
  frameLeft: number;
  frameTop: number;
  contentLeft: number;
  contentTop: number;
  contentW: number;
  contentH: number;
  overflow: string;
  scrollableY: boolean;
  scrollableX: boolean;
  scrollTop: number;
  canvasBackingW: number;
}

/** Stub Tauri internals + seed settings; must be called before page.goto(). */
export async function installTauriMock(
  page: Page,
  defaultScaleMode: ScaleMode,
  seed: MockSeed = {},
): Promise<void> {
  await page.addInitScript(
    ([mode, s]: [string, MockSeed]) => {
    const mock: any = {
      calls: [],
      touches: [],
      keys: [],
      scrolls: [],
      listeners: {},
      callbacks: {},
      nextId: 1,
      emit(event: string, payload: unknown) {
        for (const rec of mock.listeners[event] || []) {
          const cb = mock.callbacks[rec.handler];
          if (cb) cb({ event, id: rec.id, payload });
        }
      },
      feedFrame(width: number, height: number) {
        // Solid RGBA frame built in-page (a prebuilt base64 string would be
        // ~2.7 MB shipped over CDP on every feed).
        const n = width * height * 4;
        const bytes = new Uint8Array(n);
        for (let i = 0; i < n; i += 4) {
          bytes[i] = 40;
          bytes[i + 1] = 90;
          bytes[i + 2] = 180;
          bytes[i + 3] = 255;
        }
        let bin = "";
        const CHUNK = 8192;
        for (let i = 0; i < n; i += CHUNK) {
          bin += String.fromCharCode(...bytes.subarray(i, Math.min(i + CHUNK, n)));
        }
        mock.emit("render:frame", { width, height, rgba: btoa(bin) });
      },
    };
    window.__TAURI_MOCK__ = mock;

    (window as any).__TAURI_INTERNALS__ = {
      invoke(cmd: string, args: any = {}) {
        mock.calls.push({ cmd, args });
        switch (cmd) {
          case "list_devices":
            // platform:"ios" seed moves the single device onto the app's iOS
            // discovery path (list_ios_devices) so auto-connect picks it up.
            return Promise.resolve(
              s.platform === "ios" ? [] : [{ serial: "MOCKUSB1", state: "device" }],
            );
          case "list_ios_devices":
            return Promise.resolve(s.platform === "ios" ? [{ serial: "MOCKIOS1" }] : []);
          case "plugin:event|listen": {
            const rec = { id: mock.nextId++, handler: args.handler };
            (mock.listeners[args.event] ||= []).push(rec);
            return Promise.resolve(rec.id);
          }
          case "plugin:event|unlisten": {
            const list: any[] = mock.listeners[args.event] || [];
            mock.listeners[args.event] = list.filter((l) => l.id !== args.eventId);
            return Promise.resolve();
          }
          case "send_touch":
            mock.touches.push(args.input);
            return Promise.resolve();
          case "send_key":
            mock.keys.push(args);
            return Promise.resolve();
          case "send_scroll":
            mock.scrolls.push(args);
            return Promise.resolve();
          case "start_raw_session":
            return s.failConnect
              ? Promise.reject(new Error("mock: start_raw_session disabled"))
              : Promise.resolve({});
          default:
            // forward_port, wifi discovery, security panel,
            // recording, screenshots … — all benignly succeed.
            return Promise.resolve({});
        }
      },
      transformCallback(cb: (e: unknown) => void) {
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

    try {
      if (!localStorage.getItem("openmirror-settings")) {
        localStorage.setItem(
          "openmirror-settings",
          JSON.stringify({
            state: {
              requireSasVerification: s.requireSas ?? false,
              defaultScaleMode: mode,
              ...(s.theme ? { theme: s.theme } : {}),
            },
            version: 0,
          }),
        );
      }
    } catch {
      /* ignore */
    }
    },
    [defaultScaleMode, seed] as [string, MockSeed],
  );
}

/**
 * Open /dashboard and ride the app's REAL connect path (Dashboard sees the
 * mocked USB device → handleConnect → forward_port → setActiveSession →
 * navigate). Returns the pageerror collector to assert "no crash".
 */
export async function openMirrorSession(
  page: Page,
  mode: ScaleMode,
  seed: MockSeed = {},
): Promise<Error[]> {
  const pageErrors: Error[] = [];
  page.on("pageerror", (e) => pageErrors.push(e));
  await page.setViewportSize({ width: 1280, height: 720 });
  await installTauriMock(page, mode, seed);
  await page.goto("/dashboard");
  await page.waitForURL(/\/session\//, { timeout: 15000 });
  await waitForSessionPage(page);
  return pageErrors;
}

export async function waitForSessionPage(page: Page): Promise<void> {
  // Canvas renders only once activeSession is set; the render:frame listener is
  // registered in the same SessionView mount.
  await page.waitForSelector("#mirror-canvas", { state: "attached", timeout: 15000 });
  await page.waitForFunction(
    () => (window.__TAURI_MOCK__?.listeners["render:frame"]?.length ?? 0) > 0,
    undefined,
    { timeout: 15000 },
  );
}

/** Feed a frame and wait until SessionView consumed it (--frame-ratio applied). */
export async function feedFrame(page: Page, w: number, h: number): Promise<void> {
  await page.evaluate(
    ([width, height]) => window.__TAURI_MOCK__.feedFrame(width as number, height as number),
    [w, h],
  );
  const ratio = String(w / h);
  await page.waitForFunction((r: string) => {
    const f = document.querySelector(".device-frame") as HTMLElement | null;
    return !!f && f.style.getPropertyValue("--frame-ratio") === r;
  }, ratio);
}

/** D4: ratio/mode swaps morph over 150ms — assert final geometry only after
 * the CSS size transition settles. No transition ever started → getAnimations()
 * is empty on the first check (which itself forces the style recalc that would
 * create it), so this returns immediately on instant-layout paths. */
export async function waitForFrameSettle(page: Page): Promise<void> {
  await page.waitForFunction(() => {
    const f = document.querySelector(".device-frame");
    return !!f && f.getAnimations().length === 0;
  });
}

/** Click the Toolbar Scale button (the toolbar auto-hides with
 * pointer-events:none — poke it with a mousemove and wait for interactivity). */
export async function clickScaleButton(page: Page): Promise<void> {
  await page.mouse.move(400, 300);
  await page.waitForFunction(
    () => {
      const el = document.querySelector('button[title="Scale"]');
      return !!el && getComputedStyle(el).pointerEvents !== "none";
    },
    undefined,
    { timeout: 10000 },
  );
  await page.locator('button[title="Scale"]').click();
}

export async function getFrameMetrics(page: Page): Promise<FrameMetrics> {
  return page.evaluate(() => {
    const frame = document.querySelector(".device-frame") as HTMLElement;
    const container = frame.parentElement as HTMLElement;
    const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
    const cs = getComputedStyle(container);
    const fr = frame.getBoundingClientRect();
    const cr = container.getBoundingClientRect();
    const padL = parseFloat(cs.paddingLeft);
    const padR = parseFloat(cs.paddingRight);
    const padT = parseFloat(cs.paddingTop);
    const padB = parseFloat(cs.paddingBottom);
    // clientWidth/Height exclude scrollbars (getBoundingClientRect doesn't).
    return {
      scale: frame.dataset.scale ?? "",
      ratio: frame.style.getPropertyValue("--frame-ratio"),
      frameW: fr.width,
      frameH: fr.height,
      frameLeft: fr.left,
      frameTop: fr.top,
      contentLeft: cr.left + padL,
      contentTop: cr.top + padT,
      contentW: container.clientWidth - padL - padR,
      contentH: container.clientHeight - padT - padB,
      overflow: cs.overflow,
      scrollableY: container.scrollHeight > container.clientHeight,
      scrollableX: container.scrollWidth > container.clientWidth,
      scrollTop: container.scrollTop,
      canvasBackingW: canvas.width,
    };
  });
}

export async function setScrollTop(page: Page, value: number): Promise<number> {
  return page.evaluate((v: number) => {
    const c = (document.querySelector(".device-frame") as HTMLElement).parentElement as HTMLElement;
    c.scrollTop = v;
    return c.scrollTop;
  }, value);
}

export async function getScrollTop(page: Page): Promise<number> {
  return page.evaluate(() => {
    const c = (document.querySelector(".device-frame") as HTMLElement).parentElement as HTMLElement;
    return c.scrollTop;
  });
}

/** Click the canvas at an ELEMENT-relative point using raw mouse coords (no
 * Playwright scroll-into-view, which would fight the test's scroll setup). */
export async function clickCanvasAt(page: Page, ex: number, ey: number): Promise<void> {
  const pt = await page.evaluate(([x, y]) => {
    const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
    return { x: r.left + (x as number), y: r.top + (y as number) };
  }, [ex, ey]);
  await page.mouse.move(pt.x, pt.y);
  await page.mouse.down();
  await page.mouse.up();
}

export async function readTouches(page: Page): Promise<RecordedTouch[]> {
  return page.evaluate(() => window.__TAURI_MOCK__.touches.slice());
}

export async function readScrolls(page: Page): Promise<any[]> {
  return page.evaluate(() => window.__TAURI_MOCK__.scrolls.slice());
}

export async function readPersistedSettings(page: Page): Promise<any> {
  return page.evaluate(() => JSON.parse(localStorage.getItem("openmirror-settings") ?? "{}"));
}
