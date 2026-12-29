// Ticket #97 — desktop multi-touch, pinch, and gesture input.
// Synthetic TouchEvents exercise the real canvas touch handlers against the
// zero-app-seam Tauri mock; ctrl+wheel exercises trackpad pinch.

import { test, expect, type Page } from "@playwright/test";
import {
  openMirrorSession,
  feedFrame,
  waitForFrameSettle,
  verifySas,
  readMultiTouches,
  readScrolls,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

interface TouchPoint {
  id: number;
  x: number;
  y: number;
}

async function dispatchTouch(
  page: Page,
  type: "touchstart" | "touchmove" | "touchend" | "touchcancel",
  active: TouchPoint[],
  changed: TouchPoint[],
): Promise<void> {
  await page.evaluate(
    ({ type, active, changed }) => {
      const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
      const r = canvas.getBoundingClientRect();
      const make = (points: TouchPoint[]) =>
        points.map(
          (p) =>
            new Touch({
              identifier: p.id,
              target: canvas,
              clientX: r.left + p.x,
              clientY: r.top + p.y,
              pageX: r.left + p.x,
              pageY: r.top + p.y,
              radiusX: 2,
              radiusY: 2,
              force: 1,
            }),
        );
      const touches = make(active);
      canvas.dispatchEvent(
        new TouchEvent(type, {
          bubbles: true,
          cancelable: true,
          touches,
          targetTouches: touches,
          changedTouches: make(changed),
        }),
      );
    },
    { type, active, changed },
  );
}

async function wheel(page: Page, x: number, y: number, deltaY: number): Promise<void> {
  await page.evaluate(
    ({ x, y, deltaY }) => {
      const canvas = document.querySelector("#mirror-canvas") as HTMLCanvasElement;
      const r = canvas.getBoundingClientRect();
      canvas.dispatchEvent(
        new WheelEvent("wheel", {
          bubbles: true,
          cancelable: true,
          ctrlKey: true,
          clientX: r.left + x,
          clientY: r.top + y,
          deltaY,
        }),
      );
    },
    { x, y, deltaY },
  );
}

test.describe("Ticket #97 — multi-touch input", () => {
  test("two-finger touchscreen down/move/up maps every pointer and canvas size", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await verifySas(page);
    const box = (await page.locator("#mirror-canvas").boundingBox())!;

    const a = { id: 11, x: 40, y: 80 };
    const b = { id: 22, x: 140, y: 180 };
    await dispatchTouch(page, "touchstart", [a, b], [a, b]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(1);
    const down = (await readMultiTouches(page))[0];
    expect(down.width).toBe(Math.round(box.width));
    expect(down.height).toBe(Math.round(box.height));
    expect(down.frame_w).toBe(FRAME_W);
    expect(down.frame_h).toBe(FRAME_H);
    expect(down.pointers.map((p) => p.action)).toEqual(["down", "down"]);
    expect(down.pointers.map((p) => p.pointer_id)).toEqual([0, 1]);
    expect(down.pointers[0].x).toBeCloseTo(40, 0);
    expect(down.pointers[0].y).toBeCloseTo(80, 0);
    expect(down.pointers[1].x).toBeCloseTo(140, 0);
    expect(down.pointers[1].y).toBeCloseTo(180, 0);

    const a2 = { ...a, x: 30, y: 70 };
    const b2 = { ...b, x: 170, y: 220 };
    await dispatchTouch(page, "touchmove", [a2, b2], [a2, b2]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(2);
    const move = (await readMultiTouches(page))[1];
    expect(move.pointers.map((p) => p.action)).toEqual(["move", "move"]);
    expect(move.pointers.map((p) => p.pointer_id)).toEqual([0, 1]);
    expect(move.pointers[0].x).toBeCloseTo(30, 0);
    expect(move.pointers[1].y).toBeCloseTo(220, 0);

    await dispatchTouch(page, "touchend", [b2], [a2]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(3);
    const upA = (await readMultiTouches(page))[2];
    expect(upA.pointers).toHaveLength(1);
    expect(upA.pointers[0].action).toBe("up");
    expect(upA.pointers[0].pointer_id).toBe(0);

    await dispatchTouch(page, "touchend", [], [b2]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(4);
    const upB = (await readMultiTouches(page))[3];
    expect(upB.pointers).toHaveLength(1);
    expect(upB.pointers[0].action).toBe("up");
    expect(upB.pointers[0].pointer_id).toBe(1);
    expect(pageErrors).toEqual([]);
  });

  test("touchcancel and window blur cancel every active pointer", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await verifySas(page);
    const a = { id: 1, x: 20, y: 30 };
    const b = { id: 2, x: 60, y: 70 };

    await dispatchTouch(page, "touchstart", [a, b], [a, b]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(1);
    await dispatchTouch(page, "touchcancel", [], [a, b]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(2);
    const cancelled = (await readMultiTouches(page))[1];
    expect(cancelled.pointers.map((p) => p.action)).toEqual(["cancel", "cancel"]);
    expect(cancelled.pointers.map((p) => p.pointer_id).sort()).toEqual([0, 1]);

    // A fresh gesture then window blur must also release both pointers.
    await dispatchTouch(page, "touchstart", [a, b], [a, b]);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(3);
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(4);
    const blurCancel = (await readMultiTouches(page))[3];
    expect(blurCancel.pointers.map((p) => p.action)).toEqual(["cancel", "cancel"]);
    expect(blurCancel.pointers).toHaveLength(2);
    expect(pageErrors).toEqual([]);
  });

  test("trackpad pinch (ctrl+wheel) sends two pointers and lifts after idle", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await verifySas(page);

    await wheel(page, 100, 150, -50);
    await wheel(page, 100, 150, -50);
    await expect.poll(() => readMultiTouches(page).then((l) => l.length)).toBe(2);
    const first = await readMultiTouches(page);
    expect(first[0].pointers.map((p) => p.action)).toEqual(["down", "down"]);
    expect(first[0].pointers.map((p) => p.pointer_id)).toEqual([0, 1]);
    const midpointX = (first[0].pointers[0].x + first[0].pointers[1].x) / 2;
    const midpointY = (first[0].pointers[0].y + first[0].pointers[1].y) / 2;
    expect(midpointX).toBeCloseTo(100, 0);
    expect(midpointY).toBeCloseTo(150, 0);
    expect(first[1].pointers.map((p) => p.action)).toEqual(["move", "move"]);
    // Negative deltaY zooms in: pointers separate further around the cursor.
    const spread = (event: typeof first[number]) =>
      event.pointers[1].x - event.pointers[0].x;
    expect(spread(first[1])).toBeGreaterThan(spread(first[0]));
    expect(first[0].frame_w).toBe(FRAME_W);
    expect(first[0].frame_h).toBe(FRAME_H);

    await expect
      .poll(async () => {
        const list = await readMultiTouches(page);
        return list.at(-1)?.pointers.map((p) => p.action).join(",");
      })
      .toBe("up,up");
    expect(pageErrors).toEqual([]);
  });

  test("multi-touch stays blocked before SAS verification", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    const a = { id: 1, x: 20, y: 30 };
    const b = { id: 2, x: 60, y: 70 };
    await dispatchTouch(page, "touchstart", [a, b], [a, b]);
    await wheel(page, 100, 150, -50);
    await page.waitForTimeout(150);
    expect(await readMultiTouches(page)).toEqual([]);
    expect(await readScrolls(page)).toEqual([]);
    expect(pageErrors).toEqual([]);
  });

  test("iOS view-only sessions drop touchscreen gestures even after SAS", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", { platform: "ios" });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await verifySas(page);
    const a = { id: 1, x: 20, y: 30 };
    const b = { id: 2, x: 60, y: 70 };
    await dispatchTouch(page, "touchstart", [a, b], [a, b]);
    await dispatchTouch(page, "touchmove", [a, b], [a, b]);
    await dispatchTouch(page, "touchend", [], [a, b]);
    expect(await readMultiTouches(page)).toEqual([]);
    expect(pageErrors).toEqual([]);
  });
});
