// Mirror View D6 — visual polish & states (plan §5 D6, App_Flow §3.3):
//   - connection/SAS overlays anchored INSIDE the device frame: contained,
//     COVERS the frame (not just inside it), and own the hit-test at the click
//     point — the causal "blocks input" proof, with frameSize live where the
//     short-circuit would otherwise make a zero-touch assert vacuous
//   - iOS read-only banner anchored to the frame bottom (D6 change 2);
//     enforcement = input guards, proven non-vacuously with frame 1 fed
//   - toolbar stays viewport-level (never inside the frame)
//   - per-theme mirror backdrop token (plan §10 Q3): light #fff, dark #0f172a
//   - radius scales with the frame, clamped (plan §10 Q1)
//   - pre-first-frame placeholder: no geometry jump on frame 1, and the
//     last-known aspect is restored across remounts (plan §10 Q4)
//   - no hairline seam at the canvas↔bezel edge (plan §10 Q5)
// Runs against the vite dev server with the zero-app-seam Tauri mock.

import { test, expect, type Page } from "@playwright/test";
import {
  FRAME_W,
  FRAME_H,
  installTauriMock,
  openMirrorSession,
  openConnectPopover,
  openSessionMenu,
  waitForSessionPage,
  feedFrame,
  getFrameMetrics,
  readTouches,
  waitForFrameSettle,
} from "../support/tauri-mock";

/** 540/1170 === 9/19.5 exactly (same rational → identical IEEE double, so the
 * serialized --frame-ratio string matches the first-ever placeholder). */
const MATCH_PLACEHOLDER_W = 540;
const MATCH_PLACEHOLDER_H = 1170;

interface OverlayInfo {
  coversFrame: boolean;
  contained: boolean;
  background: string;
  pointerEvents: string;
}

async function getOverlayInfo(page: Page, selector: string): Promise<OverlayInfo> {
  return page.evaluate((sel) => {
    const frame = document.querySelector(".device-frame")!;
    // frame.querySelector only returns DESCENDANTS — an overlay moved out of
    // the frame is "not found" (throws below), so absence/misplacement fails
    // loudly instead of asserting a tautology.
    const el = frame.querySelector(sel) as HTMLElement | null;
    if (!el) throw new Error(`overlay not found inside frame: ${sel}`);
    const fr = frame.getBoundingClientRect();
    const er = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    return {
      // Coverage, not just containment: the overlay must span the frame (±1px
      // antialiasing) — a small badge "inside" the frame would pass `contained`
      // while leaving the canvas fully clickable.
      coversFrame:
        Math.abs(er.width - fr.width) <= 1 && Math.abs(er.height - fr.height) <= 1,
      // ≤1px tolerance: antialiased fractional edges
      contained:
        er.left >= fr.left - 1 &&
        er.top >= fr.top - 1 &&
        er.right <= fr.right + 1 &&
        er.bottom <= fr.bottom + 1,
      background: cs.backgroundColor,
      pointerEvents: cs.pointerEvents,
    };
  }, selector);
}

/** Browser-level ownership of a click point: which overlay (if any) would
 * receive the event — the canvas can only get it if nothing claims the point. */
function hitOverlayAt(page: Page, cx: number, cy: number): Promise<string | null> {
  return page.evaluate(
    ([x, y]) =>
      document
        .elementFromPoint(x as number, y as number)
        ?.closest("[data-overlay]")
        ?.getAttribute("data-overlay") ?? null,
    [cx, cy],
  );
}

function frameRect(page: Page): Promise<{ left: number; top: number; w: number; h: number }> {
  return page.evaluate(() => {
    const r = document.querySelector(".device-frame")!.getBoundingClientRect();
    return { left: r.left, top: r.top, w: r.width, h: r.height };
  });
}

test.describe("Mirror View — overlays anchored to the device frame (D6)", () => {
  test("SAS overlay: in-frame, covers it, blocks input until trust (causal)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { requireSas: true });
    await waitForSessionPage(page);
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("session:fingerprint", "ABCD EFGH IJKL MNOP"),
    );
    await page.waitForSelector('.device-frame [data-overlay="sas"]');

    const o = await getOverlayInfo(page, '[data-overlay="sas"]');
    expect(o.coversFrame).toBe(true); // coverage, not just containment
    expect(o.contained).toBe(true); // AC: no overlay escapes the frame bounds
    expect(o.background).toBe("rgba(0, 0, 0, 0.8)"); // scrim on the frame
    expect(o.pointerEvents).toBe("auto"); // blocked state → intercepts clicks

    // Frame 1 FIRST (the SAS condition is independent of hasReceivedFrame, so
    // the overlay stays up): frameSize is now live, so sendTouch WOULD fire if
    // an event leaked past the overlay — the block assertion can genuinely fail.
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await page.waitForSelector('.device-frame [data-overlay="sas"]');

    // (k) pin updated: sentence case ("Verification required").
    expect(await page.locator('[data-overlay="sas"]').innerText()).toMatch(/Verification required/);

    const m = await getFrameMetrics(page);
    const px = m.frameLeft + m.frameW / 2;
    const py = m.frameTop + m.frameH * 0.25; // OFF the centered button
    expect(await hitOverlayAt(page, px, py)).toBe("sas"); // hit-test ownership
    await page.mouse.click(px, py);
    expect(await readTouches(page)).toEqual([]); // non-vacuous: frameSize set

    // Causal release: TOFU trust → overlay gone → the SAME point reaches the
    // canvas and records a touch.
    await page.evaluate(() => window.__TAURI_MOCK__.emit("session:auto-trusted", "MOCKUSB1"));
    await page.waitForSelector('.device-frame [data-overlay="sas"]', { state: "detached" });
    await page.mouse.click(px, py);
    expect((await readTouches(page)).length).toBeGreaterThan(0);

    expect(pageErrors).toEqual([]);
  });

  test("SAS overlay's Security Panel CTA renders a visible (brand) verify button", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { requireSas: true });
    await waitForSessionPage(page);
    await page.evaluate(() =>
      window.__TAURI_MOCK__.emit("session:fingerprint", "ABCD EFGH IJKL MNOP"),
    );
    await page.waitForSelector('.device-frame [data-overlay="sas"]');

    // D6 SHOULD-4 regression guard: the overlay's own CTA opens the panel. The
    // verify button must compute a real background — a regression to the
    // undefined --color-primary yields transparent → white-on-white in the light
    // theme and the primary action becomes invisible. (The session-flow panel
    // test is env-blocked AND self-guarded, so it cannot catch this.)
    await page.getByRole("button", { name: "Verify now" }).click();
    const verify = page.getByRole("button", { name: "I've verified this code" });
    await verify.waitFor({ state: "visible" });
    const bg = await verify.evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(bg).not.toBe("rgba(0, 0, 0, 0)"); // --color-brand → rgb(59,130,246)
    expect(bg).not.toBe("transparent");

    expect(pageErrors).toEqual([]);
  });

  test("connection overlay (retry loop): in-frame, covers it, owns the hit-test", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { failConnect: true });
    await page.waitForSelector('.device-frame [data-overlay="connection"]');

    const o = await getOverlayInfo(page, '[data-overlay="connection"]');
    expect(o.coversFrame).toBe(true);
    expect(o.contained).toBe(true);
    expect(o.background).toBe("rgba(0, 0, 0, 0.7)");
    expect(o.pointerEvents).toBe("auto");

    expect(await page.locator('[data-overlay="connection"]').innerText()).toMatch(
      /Connecting|retrying/,
    );

    // Blocking proof via hit-test ownership: pre-frame frameSize is {0,0}, so a
    // zero-touch click assertion would pass even with the overlay deleted (the
    // sendTouch guard fires before hit-testing). elementFromPoint resolving to
    // THIS overlay — never the canvas — is what proves the click cannot reach
    // the device.
    const m = await getFrameMetrics(page);
    expect(await hitOverlayAt(page, m.frameLeft + m.frameW / 2, m.frameTop + m.frameH * 0.3)).toBe(
      "connection",
    );

    expect(pageErrors).toEqual([]);
  });

  test("dock + session-menu controls stay viewport-level, outside the frame", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await waitForSessionPage(page);
    // The dock is a sibling of the frame (never inside it)…
    const dock = await page.evaluate(() => {
      const frame = document.querySelector(".device-frame")!;
      const el = document.querySelector('[role="toolbar"]');
      return { found: !!el, inside: !!el && frame.contains(el) };
    });
    expect(dock.found).toBe(true); // otherwise "outside the frame" is vacuous
    expect(dock.inside).toBe(false);

    // …and so is the session-menu Scale row (§2 moved it out of the old
    // toolbar, but it must never migrate INTO the device frame either).
    await openSessionMenu(page);
    const scale = await page.evaluate(() => {
      const frame = document.querySelector(".device-frame")!;
      const el = document.querySelector('button[title="Scale"]');
      return { found: !!el, inside: !!el && frame.contains(el) };
    });
    expect(scale.found).toBe(true);
    expect(scale.inside).toBe(false);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("Mirror View — iOS read-only (plan D6 change 2, App_Flow §3.3)", () => {
  test("bottom banner anchors to the frame; input stays blocked with frames live", async ({ page }) => {
    // HF verdict (U1 #3): first-sighting auto-connect is ANDROID-only now —
    // an iOS serial never rides openMirrorSession's connect path (it parked
    // on /dashboard forever), so the session opens through the card's own
    // "Mirror" action — manual connect, exactly as the src change intends.
    const pageErrors: Error[] = [];
    page.on("pageerror", (e) => pageErrors.push(e));
    await page.setViewportSize({ width: 1280, height: 720 });
    await installTauriMock(page, "fit", { platform: "ios" });
    await page.goto("/");
    await expect(page.locator("[data-hint]")).toBeVisible({ timeout: 10000 });
    // Pin the verdict itself (same shape as HF 2's autoConnectUsb-off test):
    // the iOS device must WAIT on the surface, never connect itself.
    await page.waitForTimeout(1500);
    expect(page.url()).not.toContain("/session/");
    // Manual connect through the dock's picker (the card's own "Mirror" action).
    await openConnectPopover(page);
    await page
      .locator('[role="dialog"][aria-label="Connect a device"]')
      .getByRole("button", { name: "Mirror", exact: true })
      .click();
    await waitForSessionPage(page);
    await page.waitForSelector('.device-frame [data-overlay="readonly"]');

    const info = await page.evaluate(() => {
      const frame = document.querySelector(".device-frame")!;
      const el = frame.querySelector('[data-overlay="readonly"]') as HTMLElement | null;
      if (!el) throw new Error("ios banner not found inside frame");
      const fr = frame.getBoundingClientRect();
      const er = el.getBoundingClientRect();
      return {
        bottomAligned: Math.abs(er.bottom - fr.bottom) <= 1,
        fullSpan: Math.abs(er.width - fr.width) <= 1,
        pointerEvents: getComputedStyle(el).pointerEvents,
        text: el.textContent ?? "",
      };
    });
    expect(info.bottomAligned).toBe(true); // bottom banner ON the device
    expect(info.fullSpan).toBe(true);
    expect(info.pointerEvents).toBe("none"); // presentation; guards enforce
    // (k) pin updated: the old banner claimed a companion-setup path to
    // control (implying iOS control exists); it now states the Year-1 truth.
    expect(info.text.trim()).toBe("iPhone screen — view only. Control isn't available yet.");

    // Enforcement, non-vacuously: frame 1 sets frameSize (sendTouch would fire),
    // the banner is transparent to hit-testing so the click DOES reach the
    // canvas — and every input handler early-returns on platform "ios".
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    const m = await getFrameMetrics(page);
    const cx = m.frameLeft + m.frameW / 2;
    const cy = m.frameTop + m.frameH / 2;
    // Prove what owns the click point: the canvas (pointer-events:none banner
    // passes hit-testing through; a toolbar/overlay regression would not).
    expect(
      await page.evaluate(
        ([x, y]) => document.elementFromPoint(x as number, y as number)?.id,
        [cx, cy],
      ),
    ).toBe("mirror-canvas");
    await page.mouse.click(cx, cy);
    expect(await readTouches(page)).toEqual([]);

    expect(pageErrors).toEqual([]);
  });
});

test.describe("Mirror View — theme tokens (D6, plan §10 Q3)", () => {
  test("light theme: white mirror backdrop, radius = clamped 0.1 × short edge", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { theme: "light" });
    await waitForSessionPage(page);

    expect(await getViewportBackground(page)).toBe("rgb(255, 255, 255)");

    const radius = await page.evaluate(() =>
      parseFloat(getComputedStyle(document.querySelector(".device-frame")!).borderRadius),
    );
    expect(radius).toBeGreaterThanOrEqual(24);
    expect(radius).toBeLessThanOrEqual(48);
    // Q1 decided "scales with the rendered short edge, clamped" — pin the
    // formula itself (a FIXED value in 24–48 would satisfy the two bounds).
    const m = await getFrameMetrics(page);
    const expected = Math.min(48, Math.max(24, 0.1 * Math.min(m.frameW, m.frameH)));
    expect(Math.abs(radius - expected)).toBeLessThanOrEqual(0.5);

    expect(pageErrors).toEqual([]);
  });

  test("dark theme: #0f172a mirror backdrop (app bg token untouched)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { theme: "dark" });
    await waitForSessionPage(page);

    expect(await getViewportBackground(page)).toBe("rgb(15, 23, 42)");
    const isDark = await page.evaluate(() =>
      document.documentElement.classList.contains("dark"),
    );
    expect(isDark).toBe(true);

    expect(pageErrors).toEqual([]);
  });
});

test.describe("Mirror View — pre-first-frame placeholder (D6, plan §10 Q4)", () => {
  test("placeholder is pointer-events:none and frame 1 causes no geometry jump", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await waitForSessionPage(page);

    await page.waitForSelector("[data-frame-placeholder]");
    const pe = await page.evaluate(
      () => getComputedStyle(document.querySelector("[data-frame-placeholder]")!).pointerEvents,
    );
    expect(pe).toBe("none"); // no invisible layer may swallow streaming clicks

    const before = await frameRect(page);

    // Frame 1 matches the 9/19.5 first-ever placeholder aspect exactly → the
    // fit box must not move a pixel (the placeholder already occupies it).
    await feedFrame(page, MATCH_PLACEHOLDER_W, MATCH_PLACEHOLDER_H);
    await page.waitForFunction(() => !document.querySelector("[data-frame-placeholder]"));

    const after = await frameRect(page);
    expect(Math.abs(after.left - before.left)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.top - before.top)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.w - before.w)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.h - before.h)).toBeLessThanOrEqual(0.5);

    expect(pageErrors).toEqual([]);
  });

  test("placeholder restores the device's last-known aspect after remount", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await waitForSessionPage(page);
    // Android 20:9 — NOT 9:19.5 → written to sessionStorage on frame 1.
    await feedFrame(page, 1080, 2400);

    // Reconnect through the real path (same pattern as mirror-view.spec's
    // fresh-load test): SessionView remounts, frameSize resets, but the
    // per-device aspect must come back from storage.
    await page.goto("/");
    await waitForSessionPage(page);
    await page.waitForSelector("[data-frame-placeholder]");

    const m = await getFrameMetrics(page);
    expect(parseFloat(m.ratio)).toBeCloseTo(1080 / 2400, 6); // not the 0.4615… default

    // Frame 1 at those dims lands in the restored box — still no jump.
    const before = await frameRect(page);
    await feedFrame(page, 1080, 2400);
    await page.waitForFunction(() => !document.querySelector("[data-frame-placeholder]"));
    const after = await frameRect(page);
    expect(Math.abs(after.left - before.left)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.top - before.top)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.w - before.w)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(after.h - before.h)).toBeLessThanOrEqual(0.5);

    expect(pageErrors).toEqual([]);
  });
});

test.describe("Mirror View — fit-edge seam (D6, plan §10 Q5)", () => {
  test("no backdrop-colored gap between bezel ring and canvas on any edge", async ({ page }) => {
    // Pinned light theme: the seam logic thresholds luminance > 200 — valid only
    // against the light backdrop (#ffffff ≈ 255); a default flip to dark would
    // make "near-white" unreachable and the scan vacuous.
    const pageErrors = await openMirrorSession(page, "fit", { theme: "light" });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    // The D4 transitionend backing resize CLEARS the canvas (pre-existing
    // behavior — a streamed frame 2 repaints it in production within one frame;
    // a single-feed test would screenshot a blank white canvas instead).
    await feedFrame(page, FRAME_W, FRAME_H); // repaint at the settled backing

    // Scan a ±4px band across the midline of all four frame edges in a real
    // screenshot. Light theme: backdrop is white, so ANY near-white pixel
    // inside the black ring → canvas run is a hairline seam (luminance of the
    // mock canvas is ~103, ring ~0, backdrop ~255). The top edge lies under
    // the session-toolbar gradient (darkens only → can't false-positive; a
    // top-only seam would be masked there — left/right/bottom are decisive).
    const shot = (await page.screenshot()).toString("base64");
    const bright = await page.evaluate(async (b64) => {
      const img = new Image();
      img.src = "data:image/png;base64," + b64;
      await img.decode();
      const c = document.createElement("canvas");
      c.width = img.width;
      c.height = img.height;
      const ctx = c.getContext("2d")!;
      ctx.drawImage(img, 0, 0);
      const f = document.querySelector(".device-frame")!.getBoundingClientRect();

      const lum = (d: Uint8ClampedArray, o: number) => (d[o] + d[o + 1] + d[o + 2]) / 3;
      const hits: string[] = [];

      const midY = Math.round(f.top + f.height / 2);
      // Bands stay strictly INSIDE the 5px ring on the outer side (1px outside
      // it the drop shadow can itself be >200 luminance on white — that's
      // shadow, not a seam) and reach 1px past the edge on the canvas side.
      for (const [x0, x1] of [
        [Math.floor(f.left) - 4, Math.floor(f.left) + 1], // left: ring → canvas
        [Math.ceil(f.right) - 2, Math.ceil(f.right) + 2], // right: canvas → ring
      ]) {
        const px = ctx.getImageData(x0, midY, x1 - x0 + 1, 1).data;
        for (let i = 0; i <= x1 - x0; i++) {
          if (lum(px, i * 4) > 200) hits.push(`x=${x0 + i}`);
        }
      }

      const midX = Math.round(f.left + f.width / 2);
      for (const [y0, y1] of [
        [Math.floor(f.top) - 4, Math.floor(f.top) + 1],
        [Math.ceil(f.bottom) - 2, Math.ceil(f.bottom) + 2],
      ]) {
        const px = ctx.getImageData(midX, y0, 1, y1 - y0 + 1).data;
        for (let i = 0; i <= y1 - y0; i++) {
          if (lum(px, i * 4) > 200) hits.push(`y=${y0 + i}`);
        }
      }
      return hits;
    }, shot);

    expect(bright).toEqual([]); // any hit = backdrop leaking through a seam

    expect(pageErrors).toEqual([]);
  });
});

function getViewportBackground(page: Page): Promise<string> {
  return page.evaluate(() =>
    getComputedStyle(document.querySelector(".device-frame")!.parentElement!)
      .backgroundColor,
  );
}
