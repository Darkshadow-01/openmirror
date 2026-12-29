// U2 — mirror-session controls, wave 2 (redesign §2 — the old Toolbar's
// controls now live in the SESSION MENU, a popover on the Connect pill):
//   1. Android nav cluster — back/home/recents are raw keycode down+up pairs
//      (4/3/187) on `send_keycode`.
//   2. Home modifier guard — a BARE Home key is system nav (`send_keycode`
//      keycode 3); any modifier held keeps the DOM-mapped `send_key("Home")`
//      (Android 122 MOVE_HOME). Pairing remembers which path carried the
//      `down`, so a focus-steal flush releases on the SAME path.
//   3. Window-size presets — 720p/1080p → plugin:window|set_size; fit-to-device
//      is honestly disabled (aria-disabled + reason in the name) until a
//      frame has been fed, then measured off the
//      viewport content box (bounded chrome — never the canvas rect, which
//      counts centering slack and races the 150ms frame morph) and clamped
//      to 400..8192. The presets are INLINE chips in the session menu (no
//      sub-menu) since the step-10 HF pass.
//   4. Drag-region attribute pin — Tauri's own data-tauri-drag-region handler
//      does not exist in a plain Playwright browser (inert), so this pins the
//      ATTRIBUTE on the dock's primary-tier group only.
//
// Runs against the vite dev server with the zero-app-seam Tauri mock.

import { test, expect, type Page } from "@playwright/test";
import {
  installTauriMock,
  openMirrorSession,
  openSessionMenu,
  openSettingsSheet,
  feedFrame,
  waitForFrameSettle,
  FRAME_W,
  FRAME_H,
} from "../support/tauri-mock";

/** `send_keycode` calls only — the nav cluster and the bare-Home path. */
const keycodeCalls = (page: Page): Promise<{ keycode: number; action: string }[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.calls
      .filter((c) => c.cmd === "send_keycode")
      .map((c) => ({ keycode: c.args.keycode as number, action: c.args.action as string })),
  );

/** `send_key` payloads — the DOM-mapped path (also what `__TAURI_MOCK__.keys` holds). */
const readKeys = (page: Page): Promise<{ code: string; action: string }[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.keys.map((k) => ({ code: k.code as string, action: k.action as string })),
  );

/** `plugin:window|set_size` args, JSON-stringified — the window-size presets.
 *  Assert on contained digits, never on the exact serialization shape. */
const setSizeJson = (page: Page): Promise<string[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.calls
      .filter((c) => c.cmd === "plugin:window|set_size")
      .map((c) => JSON.stringify(c.args)),
  );

/** The dock is PERMANENT (redesign §1.1 — no auto-hide); the helper stays as
 *  a harmless "toolbar visible" settle so call sites read the same. */
async function revealToolbar(page: Page): Promise<void> {
  await expect(page.locator('[role="toolbar"]')).toHaveClass(/opacity-100/);
}

const NAV = [
  { key: "nav-back", name: "Go back", keycode: 4 },
  { key: "nav-home", name: "Go home", keycode: 3 },
  { key: "nav-recents", name: "Recent apps", keycode: 187 },
] as const;

test.describe("U2 — Android nav cluster", () => {
  test("each button sends a down→up keycode pair (Back 4, Home 3, Recents 187)", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await revealToolbar(page);
    await openSessionMenu(page);

    for (const nav of NAV) {
      const before = (await keycodeCalls(page)).length;
      const btn = page.locator(`[data-key="${nav.key}"]`);
      await expect(btn).toBeVisible();
      await expect(btn).not.toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAttribute("aria-label", nav.name);
      await btn.click();

      // Two SEQUENTIAL invokes — wait on the condition, never on time.
      await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(before + 2);
      const pair = (await keycodeCalls(page)).slice(before);
      expect(pair, `${nav.key}: down before up, same keycode`).toEqual([
        { keycode: nav.keycode, action: "down" },
        { keycode: nav.keycode, action: "up" },
      ]);
    }
    expect(pageErrors).toEqual([]);
  });

  test("control capability off honestly disables nav rows and drops all input", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { control: false },
    });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    for (const nav of NAV) {
      const btn = page.locator(`[data-key="${nav.key}"]`);
      await expect(btn).toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAccessibleName(
        new RegExp(`${nav.name} — Input control is not available in this build`, "i"),
      );
      // force: Playwright refuses aria-disabled elements; the handler guard
      // is the actual enforcement this click proves.
      await btn.click({ force: true });
    }
    expect(await keycodeCalls(page)).toEqual([]);

    // Canvas keyboard/touch/scroll handlers are guarded on the same flag.
    await page.keyboard.press("Escape");
    await page.locator("#mirror-canvas").focus();
    await page.keyboard.press("Home");
    await page.keyboard.press("KeyA");
    await page.locator("#mirror-canvas").hover();
    await page.mouse.wheel(0, 100);
    await page.locator("#mirror-canvas").click();
    await page.evaluate(() => {
      document.dispatchEvent(
        new CompositionEvent("compositionend", {
          bubbles: true,
          data: "blocked",
        }),
      );
    });
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.filter((c) =>
          [
            "send_touch",
            "send_multi_touch",
            "send_key",
            "send_keycode",
            "send_scroll",
            "send_text",
          ].includes(c.cmd),
        ).length,
      ),
    ).toBe(0);
    expect(pageErrors).toEqual([]);
  });

});

test.describe("U2 — trusted device controls", () => {
  const deviceCalls = (page: Page): Promise<string[]> =>
    page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "send_device_control")
        .map((c) => c.args.action as string),
    );

  const rows = [
    { key: "device-screen-off", action: "screen_off" },
    { key: "device-stay-awake", action: "stay_awake_on" },
    { key: "device-power", action: "power" },
    { key: "device-volume-up", action: "volume_up" },
    { key: "device-volume-down", action: "volume_down" },
  ] as const;

  test("menu rows send kind-only device controls; stay-awake toggles locally", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    for (const row of rows) {
      await expect(page.locator(`[data-key="${row.key}"]`)).not.toHaveAttribute(
        "aria-disabled",
        "true",
      );
    }
    for (const row of rows) {
      await page.locator(`[data-key="${row.key}"]`).click();
    }
    expect(await deviceCalls(page)).toEqual(rows.map((r) => r.action));

    const stayAwake = page.locator('[data-key="device-stay-awake"]');
    await expect(stayAwake).toHaveAccessibleName("Allow device to sleep On");
    await expect(stayAwake).toContainText("On");
    await stayAwake.click();
    await expect(stayAwake).toHaveAccessibleName("Keep device awake");
    await expect(stayAwake).not.toContainText("On");
    expect(await deviceCalls(page)).toEqual([
      ...rows.map((r) => r.action),
      "stay_awake_off",
    ]);
    expect(pageErrors).toEqual([]);
  });

  test("session end clears optimistic stay-awake state", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    const stayAwake = page.locator('[data-key="device-stay-awake"]');
    await stayAwake.click();
    await expect(stayAwake).toHaveAccessibleName("Allow device to sleep On");

    await page.evaluate(() =>
      (window as unknown as { __TAURI_MOCK__: { emit(e: string, p: unknown): void } }).__TAURI_MOCK__.emit(
        "session:ended",
        "MOCKUSB1",
      ),
    );
    await expect(stayAwake).toHaveAccessibleName("Keep device awake");
    expect(pageErrors).toEqual([]);
  });

  test("failed control commands surface visible error toasts", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit", { failControls: true });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    await page.locator('[data-key="device-power"]').click();
    await expect(page.getByText("Couldn't send device control")).toBeVisible();

    await page.keyboard.press("Escape");
    await page.locator("#mirror-canvas").focus();
    await page.keyboard.press("KeyA");
    await expect(page.getByText("Couldn't send key")).toBeVisible();
    expect(pageErrors).toEqual([]);
  });

  test("control capability off honestly disables device control rows and drops clicks", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { control: false },
    });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    for (const row of rows) {
      const btn = page.locator(`[data-key="${row.key}"]`);
      await expect(btn).toHaveAttribute("aria-disabled", "true");
      await expect(btn).toHaveAccessibleName(
        /Input control is not available in this build/i,
      );
      await btn.click({ force: true });
    }
    expect(await deviceCalls(page)).toEqual([]);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — keyboard Home modifier guard", () => {
  test("bare Home goes raw (keycode 3); a held modifier keeps send_key('Home')", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.locator("#mirror-canvas").focus();
    expect(await page.evaluate(() => document.activeElement?.id)).toBe("mirror-canvas");

    // Bare Home = system navigation: keycode 3 down AND up, no mapped path.
    await page.keyboard.press("Home");
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(2);
    expect(await keycodeCalls(page)).toEqual([
      { keycode: 3, action: "down" },
      { keycode: 3, action: "up" },
    ]);
    expect((await readKeys(page)).filter((k) => k.code === "Home")).toEqual([]);

    // Any modifier held → the OLD path: DOM table Home → Android 122, and
    // NOT a second keycode pair.
    await page.keyboard.press("Shift+Home");
    expect(
      (await readKeys(page)).filter((k) => k.code === "Home").map((k) => k.action),
    ).toEqual(["down", "up"]);
    expect((await keycodeCalls(page)).length).toBe(2);

    // Ctrl+Home, same contract (two modifiers held is still the text path).
    await page.keyboard.press("Control+Home");
    expect(
      (await readKeys(page)).filter((k) => k.code === "Home").map((k) => k.action),
    ).toEqual(["down", "up", "down", "up"]);
    expect((await keycodeCalls(page)).length).toBe(2);
    expect(pageErrors).toEqual([]);
  });

  test("focus steal mid-chord flushes the bare-Home up on the SAME (nav) path", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await page.locator("#mirror-canvas").focus();
    expect(await page.evaluate(() => document.activeElement?.id)).toBe("mirror-canvas");

    await page.keyboard.down("Home"); // bare → keycode 3 down, tracked as "nav"
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(1);

    await page.keyboard.down("Control"); // lone modifier still rides send_key
    await page.keyboard.down("w"); // chord consumed → dialog opens, focus moves
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    // Focus is on Cancel — the Home keyup below lands on the dialog, not the
    // canvas, so only the window-level flusher can release it (appsec U1 🟡1),
    // and it must remember WHICH path carried the `down` (U2 pairing Map).
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await page.keyboard.up("w");
    await page.keyboard.up("Control");
    await page.keyboard.up("Home");

    // The up paired on the nav path — never a mapped send_key("Home") up,
    // which would leave Android holding an unmatched MOVE_HOME.
    await expect.poll(() => keycodeCalls(page).then((l) => l.length)).toBe(2);
    expect(await keycodeCalls(page)).toEqual([
      { keycode: 3, action: "down" },
      { keycode: 3, action: "up" },
    ]);
    const keys = await readKeys(page);
    expect(keys.filter((k) => k.code === "Home")).toEqual([]);
    // Ctrl itself still pairs on the mapped path (unchanged U1 behavior).
    expect(keys.filter((k) => k.code === "ControlLeft").map((k) => k.action)).toEqual([
      "down",
      "up",
    ]);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — window-size presets", () => {
  test("720p/1080p resize; fit is frame-gated then measured into sane bounds", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit"); // NO frame fed yet
    await revealToolbar(page);
    await openSessionMenu(page);

    // (a) the window-size SUB-MENU is gone: the 3 presets are inline chips,
    // so the common case is 1 tap from the menu instead of 2, and the live
    // preset is readable without a second hop.
    const row = page.locator('[data-key="wsize"]');
    await expect(row).toBeVisible();
    await expect(row).toContainText("Window size");
    const presets = page.getByRole("group", { name: "Window size presets" });
    await expect(presets.getByRole("button")).toHaveCount(3);
    const c720 = presets.getByRole("button", { name: "720p — 1280×720" });
    const c1080 = presets.getByRole("button", { name: "1080p — 1920×1080" });
    const fit = presets.getByRole("button", { name: "Fit to device — 1:1" });
    await expect(c720).toBeVisible();
    await expect(c1080).toBeVisible();
    await expect(fit).toBeVisible();

    // ── Pre-frame: fit is honestly disabled ────────────────────────────────
    // §3.2 contract: aria-disabled + the reason carried in the accessible
    // NAME — never the `disabled` attribute (which would deaden the tooltip
    // and let a click slip past the handler guard's UI affordance).
    await expect(fit).toHaveAttribute("aria-disabled", "true");
    await expect(fit).not.toHaveAttribute("disabled", "");
    // Case-insensitive: the reason is sentence-cased to match the screenshot
    // pill's shipped casing (CR r3 🟡12).
    await expect(fit).toHaveAccessibleName(/waiting for a live frame/i);

    // ── 720p preset ────────────────────────────────────────────────────────
    await c720.click();
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(1);
    let sizes = await setSizeJson(page);
    expect(sizes[0]).toContain("1280");
    expect(sizes[0]).toContain("720");

    // ── 1080p preset (the menu never closed — the chips live IN it, so the
    //    old "reopen the dropdown" hop is gone with the sub-menu) ───────────
    await c1080.click();
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(2);
    sizes = await setSizeJson(page);
    expect(sizes[1]).toContain("1920");
    expect(sizes[1]).toContain("1080");

    // A FORCED click on the disabled chip must be dropped by the handler —
    // honest-disable is behavior, not styling (same forcing rationale as
    // HF 7: Playwright's actionability check refuses aria-disabled, and
    // forcing past it is exactly the case the guard has to survive).
    await fit.click({ force: true });
    expect(await setSizeJson(page)).toHaveLength(2);

    // ── Frame lands → fit enables and measures ─────────────────────────────
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await feedFrame(page, FRAME_W, FRAME_H); // heartbeat: keep the HF 1 watchdog clear
    await expect(fit).not.toHaveAttribute("aria-disabled", "true");
    await expect(fit).toHaveAccessibleName("Fit to device — 1:1");
    await fit.click();

    // Fit is measured off the VIEWPORT content box (constant chrome: the
    // viewport padding — the sidebar is gone in the redesign) and clamped
    // 400..8192 — assert the CALL, sane bounds, AND a bounded chrome: a
    // canvas-rect measurement counts centering slack and blows well past
    // this (CR 🔴1), which pure 400..8192 bounds cannot catch.
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(3);
    const fitJson = (await setSizeJson(page))[2];
    const dims = [...fitJson.matchAll(/-?\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
    expect(dims.length, `fit dims serialized: ${fitJson}`).toBeGreaterThanOrEqual(2);
    for (const d of dims) {
      expect(d, `fit dim in bounds: ${fitJson}`).toBeGreaterThanOrEqual(400);
      expect(d, `fit dim in bounds: ${fitJson}`).toBeLessThanOrEqual(8192);
    }
    expect(
      dims[0] - FRAME_W,
      `width chrome bounded (viewport padding, no slack): ${fitJson}`,
    ).toBeLessThanOrEqual(512);
    expect(dims[1] - FRAME_H, `height chrome bounded: ${fitJson}`).toBeLessThanOrEqual(
      512,
    );
    expect(pageErrors).toEqual([]);
  });

  test("fit preset flips native → fit and still measures bounded chrome", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "native");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await revealToolbar(page);
    await openSessionMenu(page);

    const presets = page.getByRole("group", { name: "Window size presets" });
    await presets.getByRole("button", { name: "Fit to device — 1:1" }).click();

    // The preset flips the persisted scale mode as a side effect…
    await expect(page.locator("[data-scale-chip]")).toHaveText("Fit");
    // …and measures the content box, which is invariant under the morph —
    // no settle wait, so the flip path can't race the 150ms transition.
    await expect.poll(() => setSizeJson(page).then((l) => l.length)).toBe(1);
    const fitJson = (await setSizeJson(page))[0];
    const dims = [...fitJson.matchAll(/-?\d+(?:\.\d+)?/g)].map((m) => Number(m[0]));
    expect(
      dims[0] - FRAME_W,
      `flip width chrome bounded: ${fitJson}`,
    ).toBeLessThanOrEqual(512);
    expect(dims[1] - FRAME_H, `flip height chrome bounded: ${fitJson}`).toBeLessThanOrEqual(
      512,
    );
    expect(pageErrors).toEqual([]);
  });
});

test.describe("U2 — dock chrome", () => {
  test("primary-tier group carries data-tauri-drag-region (attribute pin)", async ({ page }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await revealToolbar(page);
    // Tauri's drag handler does not exist in a plain Playwright browser —
    // the attribute is inert here, so this pins only the ATTRIBUTE on the
    // dock's primary-tier group: the div that holds the 4 sanctioned pills.
    const group = page.locator('[role="toolbar"] [data-tauri-drag-region]');
    await expect(group).toHaveCount(1);
    // …and it really is THE controls group (holds the controls), not a stray.
    expect(
      await group.evaluate((el) => el.querySelectorAll("[data-key]").length),
    ).toBeGreaterThan(0);
    expect(pageErrors).toEqual([]);
  });

  test("dock + session-menu controls expose the documented accessible names", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await revealToolbar(page);

    // Dock tier (redesign §1.1): connect leads the roving order (the dynamic
    // first-[data-key] roving/Home assertions land on it).
    expect(
      await page.evaluate(
        () => document.querySelector('[role="toolbar"] [data-key]')?.getAttribute("data-key"),
      ),
    ).toBe("connect");

    // Session-menu tier (§2): the old Toolbar's names, verbatim.
    await openSessionMenu(page);
    await expect(page.locator('[data-key="nav-back"]')).toHaveAttribute("aria-label", "Go back");
    await expect(page.locator('[data-key="nav-home"]')).toHaveAttribute("aria-label", "Go home");
    await expect(page.locator('[data-key="nav-recents"]')).toHaveAttribute(
      "aria-label",
      "Recent apps",
    );
    // (a) the row label is still visible text, and the presets are exposed as
    // a named group of chips (the sub-menu + its aria-label are gone).
    await expect(page.locator('[data-key="wsize"]')).toContainText("Window size");
    await expect(
      page.getByRole("group", { name: "Window size presets" }).getByRole("button"),
    ).toHaveCount(3);
    expect(pageErrors).toEqual([]);
  });

  test("wired capabilities unlock controls; audio mute unlocks once forwarding is on", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await openSessionMenu(page);
    const audioRow = page.locator('[data-key="audio-toggle"]');
    await expect(audioRow).toHaveAttribute("aria-disabled", "true");
    await expect(audioRow).toHaveAccessibleName(/enable audio forwarding in settings/i);
    // Clipboard backend is wired (#68) but opt-in, so the quick toggle points
    // at Settings instead of claiming the feature is missing.
    await expect(page.locator('[data-key="clipboard-toggle"]')).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await expect(page.locator('[data-key="clipboard-toggle"]')).toHaveAccessibleName(
      /enable clipboard sync in settings/i,
    );
    await page.keyboard.press("Escape");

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
    await sheet.getByRole("switch", { name: "Auto-connect over Wi-Fi LAN" }).isEnabled();
    await sheet.getByRole("switch", { name: "Audio forwarding" }).click();
    await page.keyboard.press("Escape");

    // Once forwarding is enabled, the quick mute toggle unlocks and persists.
    await openSessionMenu(page);
    await expect(audioRow).not.toHaveAttribute("aria-disabled", "true");
    await audioRow.click();
    await expect(audioRow).toHaveAccessibleName(/unmute device audio/i);
    expect(pageErrors).toEqual([]);
  });
});

test.describe("UHID input mode", () => {
  test("menu toggles physical HID mode and routes relative mouse/buttons", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);

    const row = page.locator('[data-key="input-mode"]');
    await expect(row).toHaveAccessibleName("Use physical HID input Injected");
    await expect(row).toContainText("Injected");
    await row.click();
    await expect(row).toHaveAccessibleName("Use injected input UHID");
    await expect(row).toContainText("UHID");
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls
          .filter((c) => c.cmd === "send_input_mode")
          .map((c) => c.args.mode),
      ),
    ).toEqual(["uhid"]);

    await page.keyboard.press("Escape");
    await page.locator("#mirror-canvas").focus();
    const box = await page.locator("#mirror-canvas").boundingBox();
    if (!box) throw new Error("canvas missing");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(
      box.x + box.width / 2 + 20,
      box.y + box.height / 2 + 10,
    );
    await page.mouse.up();
    await page.mouse.down({ button: "right" });
    await page.mouse.up({ button: "right" });

    const relative = await page.evaluate(() =>
      window.__TAURI_MOCK__.calls
        .filter((c) => c.cmd === "send_relative_mouse")
        .map((c) => c.args as { dx: number; dy: number; buttons: number }),
    );
    expect(relative.length).toBeGreaterThan(0);
    expect(relative.some((r) => r.buttons === 1)).toBe(true);
    expect(relative.some((r) => r.buttons === 2)).toBe(true);
    expect(relative[relative.length - 1].buttons).toBe(0);
    expect(await page.evaluate(() => window.__TAURI_MOCK__.touches.length)).toBe(0);

    // Release pointer lock before interacting with the session menu.
    await page.evaluate(() => document.exitPointerLock?.());
    await openSessionMenu(page);
    await page.locator('[data-key="input-mode"]').click();
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls
          .filter((c) => c.cmd === "send_input_mode")
          .map((c) => c.args.mode),
      ),
    ).toEqual(["uhid", "injected"]);
    expect(pageErrors).toEqual([]);
  });

  test("control capability off honestly disables input mode row", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit", {
      capabilities: { control: false },
    });
    await feedFrame(page, FRAME_W, FRAME_H);
    await waitForFrameSettle(page);
    await openSessionMenu(page);
    const row = page.locator('[data-key="input-mode"]');
    await expect(row).toHaveAttribute("aria-disabled", "true");
    await row.click({ force: true });
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls.filter((c) => c.cmd === "send_input_mode"),
      ),
    ).toEqual([]);
    expect(pageErrors).toEqual([]);
  });
});
