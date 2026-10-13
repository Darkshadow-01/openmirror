// Zero-app-seam Tauri v2 mock (Mirror View D3).
//
// Stubs `window.__TAURI_INTERNALS__` via addInitScript BEFORE any app script
// runs, so the real surface → connect → SessionView flow works unmodified:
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
  /** Never resolve start_raw_session from this 1-based call index onward —
   *  pins the handshake phase deterministically (CR r4 🟡2). 1 = the first
   *  connect hangs (S3 before any frame); 2+ = a post-stall retry hangs
   *  (S7 with a frame already seen this session). */
  holdConnectFrom?: number;
  /** Platform of the discovered device (default: the android USB MOCKUSB1).
   *  "ios" seeds the app's list_ios_devices discovery path instead. */
  platform?: "android" | "ios";
  /** Discovery returns no devices at all (surface empty-state seed). */
  noDevices?: boolean;
  /** Serials returned by list_trusted_peers (default: ["MOCKUSB1"]). */
  trustedPeers?: string[];
  /** Retention window returned by get_retention_days (default: 30). */
  retentionDays?: number;
  /** Rows clear_session_history reports (default: 3). */
  historyCount?: number;
  /** Inactivity auto-pause window returned by get_auto_pause_minutes (default: 0 = off). */
  autoPauseMinutes?: number;
  /** Serial returned by active_session_serial (default: null = no live session). */
  activeSessionSerial?: string | null;
  /** Control-events opt-in returned by get_control_events_logging (default false). */
  controlEventsLogging?: boolean;
  /** Crash-report consent returned by get_crash_reporting_enabled (default false). */
  crashReportingEnabled?: boolean;
  /** Delay stop_session's resolution by N ms (page clock) — pause/resume interleave tests. */
  stopSessionDelayMs?: number;
  /** Make establish_forward reject — auto-pause resume-failure tests. */
  failForward?: boolean;
  /** Make forward_port (USB connect) reject — HF 2 first-attempt-
   *  failure tests (auto-connect must attempt once and stop). */
  failPortForward?: boolean;
  /** Seed settings.autoConnectUsb (default: true). false = no first-sighting
   *  auto-connect — the device card waits for a manual click (HF 2). */
  autoConnectUsb?: boolean;
  /** S0 (redesign §1): leave the onboarding flag UNSET so the welcome
   *  overlay owns the first paint. Default (omitted) seeds it complete —
   *  every pre-redesign test expects to land on the surface directly. */
  onboardingIncomplete?: boolean;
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
  /** start_raw_session invocations so far (holdConnectFrom pins a call). */
  startCalls: number;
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
      startCalls: 0,
      callbacks: {},
      nextId: 1,
      emit(event: string, payload: unknown) {
        for (const rec of mock.listeners[event] || []) {
          const cb = mock.callbacks[rec.handler];
          if (cb) cb({ event, id: rec.id, payload });
        }
      },
      feedFrame(width: number, height: number) {
        // Track C receive path: store the newest frame, then emit the tiny
        // {width,height} ping — exactly the production split (bytes are PULLED
        // over the stubbed `frame:` protocol fetch below, never event-carried).
        const n = width * height * 4;
        const bytes = new Uint8Array(n);
        for (let i = 0; i < n; i += 4) {
          bytes[i] = 40;
          bytes[i + 1] = 90;
          bytes[i + 2] = 180;
          bytes[i + 3] = 255;
        }
        mock.frameSlot = { width, height, bytes };
        mock.emit("render:frame", { width, height });
      },
    };
    window.__TAURI_MOCK__ = mock;

    // Track C: serve the `frame:` protocol fetch FROM THE IN-PAGE SLOT —
    // specs exercise the REAL receive path (fetch → arrayBuffer → ImageData →
    // putImageData) with no fallback branch keeping the old base64 decode
    // alive. Mirrors the Rust handler: take() newest-wins, 204 when empty,
    // same response headers (x-frame-w/h carry the dims).
    const realFetch = window.fetch.bind(window);
    window.fetch = ((input: any, init?: any) => {
      const url = typeof input === "string" ? input : String(input?.url ?? "");
      if (!url.startsWith("frame://")) return realFetch(input, init);
      const slot = mock.frameSlot;
      if (!slot) return Promise.resolve(new Response(null, { status: 204 }));
      mock.frameSlot = undefined; // take() — slot cleared, next GET = 204
      return Promise.resolve(
        new Response(slot.bytes, {
          status: 200,
          headers: {
            "content-type": "application/octet-stream",
            "x-frame-w": String(slot.width),
            "x-frame-h": String(slot.height),
          },
        }),
      );
    }) as typeof window.fetch;

    const trustedPeers: string[] = [...(s.trustedPeers ?? ["MOCKUSB1"])];
    let retentionDays = s.retentionDays ?? 30;
    let historyCount = s.historyCount ?? 3;
    let autoPauseMin = s.autoPauseMinutes ?? 0;
    const activeSessionSerial = s.activeSessionSerial ?? null;
    let controlEventsLogging = s.controlEventsLogging ?? false;
    let crashReportingEnabled = s.crashReportingEnabled ?? false;
    const stopSessionDelayMs = s.stopSessionDelayMs ?? 0;
    const failForward = s.failForward ?? false;
    const failPortForward = s.failPortForward ?? false;

    (window as any).__TAURI_INTERNALS__ = {
      // getCurrentWindow() reads `metadata.currentWindow.label` before its
      // first invoke — the U2 window-size presets hit that path.
      metadata: { currentWindow: { label: "main" } },
      invoke(cmd: string, args: any = {}) {
        mock.calls.push({ cmd, args });
        switch (cmd) {
          case "list_trusted_peers":
            return Promise.resolve([...trustedPeers]);
          case "revoke_trusted_peer": {
            const i = trustedPeers.indexOf(args.serial);
            if (i >= 0) trustedPeers.splice(i, 1);
            return Promise.resolve();
          }
          case "get_retention_days":
            return Promise.resolve(retentionDays);
          case "set_retention_days":
            retentionDays = args.days;
            return Promise.resolve();
          case "clear_session_history": {
            const n = historyCount;
            historyCount = 0;
            return Promise.resolve(n);
          }
          case "get_auto_pause_minutes":
            return Promise.resolve(autoPauseMin);
          case "set_auto_pause_minutes":
            autoPauseMin = args.minutes;
            return Promise.resolve();
          case "active_session_serial":
            return Promise.resolve(activeSessionSerial);
          case "get_control_events_logging":
            return Promise.resolve(controlEventsLogging);
          case "set_control_events_logging":
            controlEventsLogging = args.enabled;
            return Promise.resolve();
          case "get_crash_reporting_enabled":
            return Promise.resolve(crashReportingEnabled);
          case "set_crash_reporting_enabled":
            crashReportingEnabled = args.enabled;
            return Promise.resolve();
          case "stop_session":
            // Optional delay (page clock) — the F1 pause/resume interleave test
            // needs the stop in flight while it dispatches its burst.
            return stopSessionDelayMs
              ? new Promise((r) => setTimeout(r, stopSessionDelayMs)).then(
                  () => ({}),
                )
              : Promise.resolve({});
          case "forward_port":
            return failPortForward
              ? Promise.reject(new Error("mock: forward_port failed"))
              : Promise.resolve({});
          case "establish_forward":
            return failForward
              ? Promise.reject(new Error("mock: establish_forward failed"))
              : Promise.resolve({});
          case "list_devices":
            // platform:"ios" seed moves the single device onto the app's iOS
            // discovery path (list_ios_devices) — auto-connect must NOT pick
            // it up (Android-only candidates, HF verdict U1 #3); noDevices
            // seeds the surface empty state.
            return Promise.resolve(
              s.noDevices || s.platform === "ios"
                ? []
                : [{ serial: "MOCKUSB1", state: "device" }],
            );
          case "list_ios_devices":
            return Promise.resolve(
              s.noDevices ? [] : s.platform === "ios" ? [{ serial: "MOCKIOS1" }] : [],
            );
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
          case "start_raw_session": {
            // CR r4 🟡2: a test can pin the handshake phase by holding the
            // call open — call 1 = S3 before any frame, call 2+ = the retry
            // loop re-entered after a stall.
            mock.startCalls = (mock.startCalls ?? 0) + 1;
            if (s.holdConnectFrom != null && mock.startCalls >= s.holdConnectFrom)
              return new Promise(() => {});
            return s.failConnect
              ? Promise.reject(new Error("mock: start_raw_session disabled"))
              : Promise.resolve({});
          }
          default:
            // forward_port, wifi discovery, security panel,
            // screenshots … — all benignly succeed.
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
      convertFileSrc(path: string, protocol?: string) {
        // The frame: protocol URL must survive unmodified so the fetch stub
        // above can match it; every other call site keeps the passthrough.
        return protocol === "frame" ? `frame://localhost/${path}` : path;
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
              ...(s.autoConnectUsb === false ? { autoConnectUsb: false } : {}),
              ...(s.theme ? { theme: s.theme } : {}),
            },
            version: 0,
          }),
        );
      }
      // S0 (redesign §1): flag complete by default so tests land on the
      // surface; `onboardingIncomplete` opts a test INTO the welcome overlay.
      if (!s.onboardingIncomplete) {
        localStorage.setItem("openmirror_onboarding_complete", "true");
      } else {
        localStorage.removeItem("openmirror_onboarding_complete");
      }
    } catch {
      /* ignore */
    }
    },
    [defaultScaleMode, seed] as [string, MockSeed],
  );
}

/**
 * Open the SINGLE surface (`/`) and ride the app's REAL connect path
 * (redesign §1 — no more /dashboard route): discovery sees the mocked USB
 * device → first-sighting auto-connect → forward_port → setActiveSession →
 * SessionView swaps in. Returns the pageerror collector to assert "no crash".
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
  await page.goto("/");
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

/** U1 HF 1: advance an INSTALLED page clock in slices, feeding a frame per
 *  slice — models "the device keeps streaming while the user is idle". The
 *  G4 pause clock measures INPUT idle, not frame liveness, so feeding never
 *  prevents the pause. (Historical: a 2s frame-gap watchdog used to trip on
 *  unsliced jumps — disconnect is now event-driven via session:ended, so
 *  slicing only keeps each tick realistic.) SLICE stays under the mock poll
 *  interval with margin for evaluate overhead between slices. */
export async function idleStreaming(page: Page, ms: number): Promise<void> {
  const SLICE = 1200;
  for (let t = 0; t < ms; t += SLICE) {
    await feedFrame(page, FRAME_W, FRAME_H);
    await page.clock.fastForward(Math.min(SLICE, ms - t));
  }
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

/** Open the dock popovers (redesign §1.2) — the pill click path tests use.
 *  Each is idempotent-ish: click the pill, wait for the destination. */
export async function openConnectPopover(page: Page): Promise<void> {
  await page.locator('[data-key="connect"]').click();
  await page.locator('[role="dialog"][aria-label="Connect a device"]').waitFor();
}

export async function openSessionMenu(page: Page): Promise<void> {
  await page.locator('[data-key="connect"]').click();
  await page.locator('[role="dialog"][aria-label="Session menu"]').waitFor();
}

export async function openSettingsSheet(page: Page): Promise<void> {
  await page.locator('[data-key="settings"]').click();
  await page.getByRole("dialog", { name: "Settings" }).waitFor();
}

/** Click the session-menu Scale row (redesign §2 — Scale moved from the old
 *  Toolbar into the session menu, anchored to the Connect pill). Idempotent:
 *  the menu stays open across a scale click, and the Connect pill would
 *  TOGGLE it closed — so only open it when it isn't already up. */
export async function clickScaleButton(page: Page): Promise<void> {
  const menu = page.locator('[role="dialog"][aria-label="Session menu"]');
  if ((await menu.count()) === 0) await openSessionMenu(page);
  await page.locator('button[title="Scale"]').click();
  // The row does not close its own menu (it is an in-place cycle) — dismiss it
  // so later canvas interactions are not aimed through an open popover.
  if ((await menu.count()) > 0) await page.keyboard.press("Escape");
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

// ── C3 clipboard seed (desktop → device `send_clipboard`) ───────────────────

/** `send_clipboard` invoke args. `text` is asserted ONLY against a
 *  test-chosen marker — never rendered back into a page assertion that
 *  could itself surface content. */
export async function readClipboardSends(
  page: Page,
): Promise<{ serial: string; text: string }[]> {
  return page.evaluate(() =>
    window.__TAURI_MOCK__.calls
      .filter((c) => c.cmd === "send_clipboard")
      .map((c) => ({ serial: c.args.serial as string, text: c.args.text as string })),
  );
}

/** C3: stub `navigator.clipboard.readText` per scenario so tests never
 *  depend on headless clipboard permissions — the app reads inside the
 *  click gesture, so a runtime define (configurable own property) shadows
 *  the prototype getter after boot. Every mode counts reads on
 *  `window.__CLIPBOARD_READS__`: an honestly-disabled control must not
 *  touch the OS clipboard at all. `"missing"` models no readText (API
 *  unavailable — the WebKitGTK unknown this suite must degrade on), and
 *  `"over-cap"` / `"at-cap"` / `"multibyte"` build their payloads IN-PAGE
 *  (a 256 KiB+ string is cheaper to synthesize than to ship over CDP). */
export type ClipboardStubMode =
  | "text"
  | "empty"
  | "denied"
  | "missing"
  | "over-cap"
  | "at-cap"
  | "multibyte";

export async function stubClipboard(
  page: Page,
  mode: ClipboardStubMode,
  value = "",
): Promise<void> {
  await page.evaluate(
    ([m, v]) => {
      const w = window as any;
      w.__CLIPBOARD_READS__ = 0;
      const wrap = (impl: () => Promise<string>) => async () => {
        w.__CLIPBOARD_READS__ += 1;
        return impl();
      };
      let readText: (() => Promise<string>) | undefined;
      if (m === "text") readText = wrap(async () => v as string);
      else if (m === "empty") readText = wrap(async () => "");
      // 262145 bytes (cap + 1) / exactly 262144 / 200 000 chars × 2 UTF-8
      // bytes = 400 000 bytes (a naive .length check would wave that one
      // through).
      else if (m === "over-cap") readText = wrap(async () => "a".repeat(262145));
      else if (m === "at-cap") readText = wrap(async () => "a".repeat(262144));
      else if (m === "multibyte") readText = wrap(async () => "é".repeat(200000));
      else if (m === "denied")
        readText = wrap(async () => {
          throw new DOMException("denied", "NotAllowedError");
        });
      Object.defineProperty(window.navigator, "clipboard", {
        value: readText ? { readText } : {},
        configurable: true,
      });
    },
    [mode, value] as [string, string],
  );
}

/** Reads of the OS clipboard since the last `stubClipboard` (0 = never
 *  touched, also the pre-stub default). */
export async function clipboardReads(page: Page): Promise<number> {
  return page.evaluate(() => (window as any).__CLIPBOARD_READS__ ?? 0);
}
