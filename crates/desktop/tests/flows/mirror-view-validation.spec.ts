// Mirror View D7 — validation matrix (automated portion). Plan §5 D7:
//   1. Aspect: 19.5:9 / landscape / Android 20:9 / iPad 4:3 — rendered frame
//      matches source aspect within 1px; canvas ≡ frame (no distortion/seams),
//      with evidence screenshots in /tmp/opencode/.
//   2. DPR: 100 / 125 / 150 / 200% — backing == CSS×DPR, canvas fills frame
//      (no seam), touch payload stays CSS-based (DPR-independent).
//   3. Input: corners+center × fit/native/integer × portrait/landscape.
//      Device-side getevent verification is unavailable here — payload
//      consistency + Rust unit tests (controls/input.rs) carry the exact math;
//      this matrix proves the frontend contract end-to-end, incl. under the
//      scroll containers of native/integer.
//   4. Capture: Rust-side D5 tests (cargo --features ffmpeg) — cited in report.
//   5. Perf: by-construction grep — cited in report.
//   6. Platforms: local Linux evidence; CI unit-tests all 3 OSes but runs no
//      GUI/display automation off Linux — cited in report.
//
// Runs against the vite dev server (npx playwright test) with the zero-app-seam
// Tauri mock. No app code touched for testability.

import { test, expect, type Page } from "@playwright/test";
import {
  FRAME_W,
  FRAME_H,
  openMirrorSession,
  feedFrame,
  getFrameMetrics,
  readTouches,
  waitForFrameSettle,
  type ScaleMode,
} from "../support/tauri-mock";

async function canvasRect(page: Page): Promise<{ w: number; h: number }> {
  return page.evaluate(() => {
    const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
    return { w: r.width, h: r.height };
  });
}

/**
 * Click an element-relative point once the toolbar yields it.
 *
 * Toolbar yield contract (HF-8, verdict 2026-10-08): the bar auto-hides 3s
 * after the last mousemove EVEN with the pointer parked on a control, and
 * only the actual control boxes take pointer hits while visible. Points under
 * a control therefore resolve on their own after the hide; points elsewhere
 * resolve immediately. Model real usage: position the cursor, wait until
 * hit-testing resolves to the canvas, then press without moving (any move
 * re-shows the toolbar for another 3s). The feed-first line keeps the U1 HF 1
 * stalled overlay from covering a slow matrix loop (it blocks hit-testing by
 * design — it is a blocked state).
 */
async function tapCanvasPoint(
  page: Page,
  ex: number,
  ey: number,
  w: number = FRAME_W,
  h: number = FRAME_H,
): Promise<void> {
  // Feed the CALLER's orientation dims: a portrait feed would morph a
  // landscape frame mid-tap and invalidate the rect/scroll around it.
  await feedFrame(page, w, h);
  const pt = await page.evaluate(([x, y]) => {
    const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
    return { x: r.left + (x as number), y: r.top + (y as number) };
  }, [ex, ey]);
  await page.mouse.move(pt.x, pt.y);
  // 10s: toolbar yield is 3s — if hit-testing never resolves to the canvas
  // (toolbar regression, hold regression), fail fast with this rationale
  // instead of burning the 60s test budget on an opaque inherited timeout.
  // Frames are fed while unresolved: a >2s gap trips the HF 1 stalled
  // overlay, which also blocks hit-testing and would mask the yield.
  const deadline = Date.now() + 10_000;
  let hit: string | null = null;
  while (Date.now() < deadline && hit !== "mirror-canvas") {
    hit = await page.evaluate(
      ([x, y]) => document.elementFromPoint(x as number, y as number)?.id ?? null,
      [pt.x, pt.y],
    );
    if (hit !== "mirror-canvas") {
      await feedFrame(page, w, h);
      await page.waitForTimeout(200);
    }
  }
  if (hit !== "mirror-canvas") {
    throw new Error(
      `tapCanvasPoint: never resolved to the canvas (last hit: ${hit}) — ` +
        "toolbar/overlay regression at the yield point",
    );
  }
  await page.mouse.down();
  await page.mouse.up();
}

/**
 * Scroll the viewport container so an element-relative point is on-screen.
 * fit (overflow:hidden) no-ops; native/integer need this because the frame
 * exceeds the viewport. Deliberately not Playwright's scroll-into-view — we
 * control the scroll and then prove coords stay element-relative.
 */
async function ensureVisible(page: Page, ex: number, ey: number): Promise<void> {
  await page.evaluate(
    ([x, y]) => {
      const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
      const holder = (document.querySelector(".device-frame") as HTMLElement).parentElement as HTMLElement;
      const r = canvas.getBoundingClientRect();
      const hr = holder.getBoundingClientRect();
      holder.scrollTop += r.top + (y as number) - (hr.top + hr.height / 2);
      holder.scrollLeft += r.left + (x as number) - (hr.left + hr.width / 2);
    },
    [ex, ey],
  );
}

// ── D7.1 Aspect correctness ────────────────────────────────────────────────

const ASPECT_CASES = [
  // 19.5:9 exactly: 1080 × 19.5/9 = 2340 (the evidence label must match the
  // device class the plan enumerates — a "19.5:9" artifact of other dims lies).
  { slug: "19p5x9-portrait", name: "iPhone 19.5:9 portrait", w: 1080, h: 2340 },
  { slug: "landscape", name: "same device landscape", w: 2340, h: 1080 },
  { slug: "android-20x9", name: "Android 20:9 portrait", w: 1080, h: 2400 },
  { slug: "ipad-4x3", name: "iPad 4:3", w: 1600, h: 1200 },
];

test.describe("Mirror View — validation matrix (D7)", () => {
  test("renders every device aspect within 1px of source, undistorted (D7.1)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    for (const c of ASPECT_CASES) {
      await feedFrame(page, c.w, c.h);
      await waitForFrameSettle(page);
      const m = await getFrameMetrics(page);

      // CSS fit: scale = min(contentW/w, contentH/h) — .device-frame's
      // container-query min() must agree within 1px.
      const scale = Math.min(m.contentW / c.w, m.contentH / c.h);
      const expW = c.w * scale;
      const expH = c.h * scale;
      expect(Math.abs(m.frameW - expW), `${c.name}: width vs CSS fit`).toBeLessThanOrEqual(1);
      expect(Math.abs(m.frameH - expH), `${c.name}: height vs CSS fit`).toBeLessThanOrEqual(1);

      // No stretching: rendered frame width == source aspect × rendered height
      expect(
        Math.abs(m.frameW - (c.w / c.h) * m.frameH),
        `${c.name}: aspect (distortion)`,
      ).toBeLessThanOrEqual(1);
      // --frame-ratio carries the source dims exactly
      expect(parseFloat(m.ratio), `${c.name}: --frame-ratio`).toBeCloseTo(c.w / c.h, 9);

      // Canvas ≡ frame: bezel is a layout-neutral shadow, so any gap/overlap
      // between canvas and frame box is a seam or a squeeze.
      const g = await page.evaluate(() => {
        const f = document.querySelector(".device-frame")!.getBoundingClientRect();
        const r = (document.querySelector("#mirror-canvas") as HTMLCanvasElement).getBoundingClientRect();
        return {
          dw: Math.abs(f.width - r.width),
          dh: Math.abs(f.height - r.height),
          dleft: Math.abs(f.left - r.left),
          dtop: Math.abs(f.top - r.top),
        };
      });
      expect(Math.max(g.dw, g.dh, g.dleft, g.dtop), `${c.name}: canvas seam`).toBeLessThanOrEqual(1);

      await page.screenshot({ path: `/tmp/opencode/d7-aspect-${c.slug}.png` });
    }
    expect(pageErrors).toEqual([]);
  });

  // ── D7.2 DPR ─────────────────────────────────────────────────────────────

  for (const dpr of [1, 1.25, 1.5, 2]) {
    test.describe(`DPR ${Math.round(dpr * 100)}%`, () => {
      test.use({ deviceScaleFactor: dpr });

      test(`backing == CSS×DPR, no seam, CSS-based touch (D7.2 @ ${dpr})`, async ({ page }) => {
        test.setTimeout(60_000); // band tap may wait out the 3s toolbar auto-hide
        const pageErrors = await openMirrorSession(page, "fit");
        await feedFrame(page, FRAME_W, FRAME_H);
        await waitForFrameSettle(page);

        const st = await page.evaluate(() => {
          const f = document.querySelector(".device-frame")!.getBoundingClientRect();
          const c = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
          const r = c.getBoundingClientRect();
          return {
            dpr: window.devicePixelRatio,
            backW: c.width,
            backH: c.height,
            cssW: r.width,
            cssH: r.height,
            seam: Math.max(Math.abs(f.width - r.width), Math.abs(f.height - r.height)),
          };
        });
        expect(st.dpr).toBe(dpr);
        // Backing tracks CSS×DPR exactly (app uses Math.floor) — full-res at
        // every DPR (no blurry canvas) …
        expect(st.backW).toBe(Math.floor(st.cssW * dpr));
        expect(st.backH).toBe(Math.floor(st.cssH * dpr));
        // … and no seam: canvas still fills the frame
        expect(st.seam).toBeLessThanOrEqual(1);

        // Touch payload is CSS-based → identical contract at every DPR.
        // (16,16): inset past the rounded-corner mask — hit-testing falls
        // through clipped pixels, and the mask radius varies with frame size.
        await ensureVisible(page, 16, 16);
        await tapCanvasPoint(page, 16, 16);
        const ts = await readTouches(page);
        const t = ts[ts.length - 1];
        expect(t).toBeTruthy();
        expect(t.width).toBe(Math.round(st.cssW));
        expect(t.height).toBe(Math.round(st.cssH));
        expect(Math.abs(t.x - 16)).toBeLessThanOrEqual(1.5);
        expect(Math.abs(t.y - 16)).toBeLessThanOrEqual(1.5);

        expect(pageErrors).toEqual([]);
      });
    });
  }

  // ── D7.3 Input: corners+center × modes × orientations ────────────────────

  const MODES: ScaleMode[] = ["fit", "native", "integer"];
  const ORIENTS = [
    { name: "portrait", w: FRAME_W, h: FRAME_H },
    { name: "landscape", w: FRAME_H, h: FRAME_W },
  ];

  for (const mode of MODES) {
    test(`corners+center tap accuracy in ${mode}, both orientations (D7.3)`, async ({ page }) => {
      test.setTimeout(60_000); // up to 4 band taps × 3s toolbar auto-hide
      const pageErrors = await openMirrorSession(page, mode);
      for (const o of ORIENTS) {
        await feedFrame(page, o.w, o.h);
        await waitForFrameSettle(page);
        const rect = await canvasRect(page);

        // Corners are inset 16px: .device-frame's border-radius + overflow
        // mask the outermost pixels of the rounded corners (they are not
        // device screen — the reference behaves the same), and hit-testing
        // falls through there. 16px is inside the rounded rect for every
        // radius the clamp can produce (needs ≥ 0.293 × radius ≤ 48). EXACT
        // (0,0)/(w,0)/(0,h)/(w,h)/(center) math is pinned Rust-side by
        // controls::input::tests::test_map_touch_corners_and_center.
        const pts: Array<[number, number, string]> = [
          [16, 16, "top-left"],
          [rect.w - 16, 16, "top-right"],
          [16, rect.h - 16, "bottom-left"],
          [rect.w - 16, rect.h - 16, "bottom-right"],
          [Math.floor(rect.w / 2), Math.floor(rect.h / 2), "center"],
        ];

        for (const [ex, ey, label] of pts) {
          await ensureVisible(page, ex, ey);
          const n = (await readTouches(page)).length;
          await tapCanvasPoint(page, ex, ey, o.w, o.h);
          const ts = await readTouches(page);
          expect(ts.length, `${mode}/${o.name}/${label}: tap registered`).toBeGreaterThan(n);
          const t = ts[ts.length - 1];
          const ctx = `${mode}/${o.name}/${label}`;

          // D1 contract: coords are canvas-element-relative — scroll (native/
          // integer containers scrolled above) must not shift them.
          expect(Math.abs(t.x - ex), `${ctx}: x element-relative`).toBeLessThanOrEqual(1.5);
          expect(Math.abs(t.y - ey), `${ctx}: y element-relative`).toBeLessThanOrEqual(1.5);

          // Fresh sizing: payload width/height == live canvas CSS, dims == fed frame
          expect(t.width, `${ctx}: width`).toBe(Math.round(rect.w));
          expect(t.height, `${ctx}: height`).toBe(Math.round(rect.h));
          expect(t.frame_w, `${ctx}: frame_w`).toBe(o.w);
          expect(t.frame_h, `${ctx}: frame_h`).toBe(o.h);
          // Device projection (coord/size × frame) is a chained restatement of
          // the three asserts above and can never fail after them — its math is
          // pinned Rust-side (controls::input) where it is exact.
        }
      }
      expect(pageErrors).toEqual([]);
    });
  }
});
