// Ticket #99 — desktop keyboard forwarding: modifiers/meta state, characters,
// repeats, navigation, Unicode character fallback, IME composition text,
// shortcut non-leak, and focus-loss pairing.

import { test, expect, type Page } from "@playwright/test";
import { openMirrorSession } from "../support/tauri-mock";

interface KeyCall {
  code: string;
  action: string;
  modifiers: number | null;
  character: string | null;
}

const keyEvents = (page: Page): Promise<KeyCall[]> =>
  page.evaluate(() =>
    window.__TAURI_MOCK__.keys.map((k) => ({
      code: String(k.code),
      action: String(k.action),
      modifiers: typeof k.modifiers === "number" ? k.modifiers : null,
      character: typeof k.character === "string" ? k.character : null,
    })),
  );

const textEvents = (page: Page): Promise<string[]> =>
  page.evaluate(() => [...window.__TAURI_MOCK__.texts]);

const clearRecorded = (page: Page): Promise<void> =>
  page.evaluate(() => {
    window.__TAURI_MOCK__.keys.length = 0;
    window.__TAURI_MOCK__.texts.length = 0;
  });

async function focusCanvas(page: Page): Promise<void> {
  await page.locator("#mirror-canvas").focus();
  expect(await page.evaluate(() => document.activeElement?.id)).toBe(
    "mirror-canvas",
  );
}

test.describe("#99 — keyboard mapping, modifiers, repeats, and text", () => {
  test("forwards characters, modifiers, navigation, repeats, and paired ups", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await focusCanvas(page);

    // Printable key: character on both Down and Up.
    await page.keyboard.press("KeyA");
    expect(await keyEvents(page)).toEqual([
      { code: "KeyA", action: "down", modifiers: 0, character: "a" },
      { code: "KeyA", action: "up", modifiers: 0, character: "a" },
    ]);

    // Shift+KeyA carries SHIFT meta-state and the produced uppercase char.
    await clearRecorded(page);
    await page.keyboard.down("Shift");
    await page.keyboard.down("KeyA");
    await page.keyboard.up("KeyA");
    await page.keyboard.up("Shift");
    expect(await keyEvents(page)).toEqual([
      { code: "ShiftLeft", action: "down", modifiers: 0x1, character: null },
      { code: "KeyA", action: "down", modifiers: 0x1, character: "A" },
      { code: "KeyA", action: "up", modifiers: 0x1, character: "A" },
      { code: "ShiftLeft", action: "up", modifiers: 0x1, character: null },
    ]);

    // Ctrl+KeyX carries CTRL meta-state and suppresses the character so the
    // device applies it as a modified key, not text input.
    await clearRecorded(page);
    await page.keyboard.press("Control+KeyX");
    expect(await keyEvents(page)).toEqual([
      { code: "ControlLeft", action: "down", modifiers: 0x1000, character: null },
      { code: "KeyX", action: "down", modifiers: 0x1000, character: null },
      { code: "KeyX", action: "up", modifiers: 0x1000, character: null },
      { code: "ControlLeft", action: "up", modifiers: 0x1000, character: null },
    ]);

    // Navigation key still rides send_key with its code paired both ways.
    await clearRecorded(page);
    await page.keyboard.press("ArrowDown");
    expect(await keyEvents(page)).toEqual([
      { code: "ArrowDown", action: "down", modifiers: 0, character: null },
      { code: "ArrowDown", action: "up", modifiers: 0, character: null },
    ]);

    // Repeat: a held key sends repeated Down events (upstream keydown repeat).
    await clearRecorded(page);
    await page.keyboard.down("KeyB");
    await page.keyboard.down("KeyB");
    await page.keyboard.up("KeyB");
    expect(await keyEvents(page)).toEqual([
      { code: "KeyB", action: "down", modifiers: 0, character: "b" },
      { code: "KeyB", action: "down", modifiers: 0, character: "b" },
      { code: "KeyB", action: "up", modifiers: 0, character: "b" },
    ]);

    // A non-ASCII character on a mapped key and an unmapped keyboard code
    // both forward the actual Unicode scalar for backend/device fallback.
    await clearRecorded(page);
    await page.evaluate(() => {
      const canvas = document.querySelector("#mirror-canvas")!;
      for (const [type, code, key] of [
        ["keydown", "KeyE", "é"],
        ["keyup", "KeyE", "é"],
        ["keydown", "UnmappedKey", "🚀"],
        ["keyup", "UnmappedKey", "🚀"],
      ]) {
        canvas.dispatchEvent(
          new KeyboardEvent(type, {
            code,
            key,
            bubbles: true,
            cancelable: true,
          }),
        );
      }
    });
    expect(await keyEvents(page)).toEqual([
      { code: "KeyE", action: "down", modifiers: 0, character: "é" },
      { code: "KeyE", action: "up", modifiers: 0, character: "é" },
      { code: "UnmappedKey", action: "down", modifiers: 0, character: "🚀" },
      { code: "UnmappedKey", action: "up", modifiers: 0, character: "🚀" },
    ]);

    expect(pageErrors).toEqual([]);
  });

  test("suppresses composition/dead preedit and commits Unicode text once", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await focusCanvas(page);

    await page.evaluate(() => {
      const canvas = document.querySelector("#mirror-canvas")!;
      canvas.dispatchEvent(
        new CompositionEvent("compositionstart", { bubbles: true }),
      );
    });
    await page.keyboard.press("KeyI");
    expect(await keyEvents(page)).toEqual([]);

    await page.evaluate(() => {
      const canvas = document.querySelector("#mirror-canvas")!;
      canvas.dispatchEvent(
        new CompositionEvent("compositionend", {
          bubbles: true,
          data: "こんにちは 🚀",
        }),
      );
    });
    expect(await textEvents(page)).toEqual(["こんにちは 🚀"]);
    expect(
      await page.evaluate(() =>
        window.__TAURI_MOCK__.calls
          .filter((c) => c.cmd === "send_text")
          .map((c) => c.args),
      ),
    ).toEqual([{ serial: "MOCKUSB1", text: "こんにちは 🚀" }]);

    // Dead key produces no key/text event.
    await clearRecorded(page);
    await page.evaluate(() => {
      const canvas = document.querySelector("#mirror-canvas")!;
      for (const type of ["keydown", "keyup"]) {
        canvas.dispatchEvent(
          new KeyboardEvent(type, {
            code: "Quote",
            key: "Dead",
            bubbles: true,
            cancelable: true,
          }),
        );
      }
    });
    expect(await keyEvents(page)).toEqual([]);
    expect(await textEvents(page)).toEqual([]);

    // Composition reset leaves normal key forwarding working.
    await page.keyboard.press("KeyA");
    expect(await keyEvents(page)).toEqual([
      { code: "KeyA", action: "down", modifiers: 0, character: "a" },
      { code: "KeyA", action: "up", modifiers: 0, character: "a" },
    ]);
    expect(pageErrors).toEqual([]);
  });

  test("focus loss flushes held keys with their original metadata", async ({
    page,
  }) => {
    const pageErrors = await openMirrorSession(page, "fit");
    await focusCanvas(page);

    // Hold A first, then add Shift: the A up must still carry character "a"
    // and modifiers 0 (the metadata from the Down), while Shift releases its
    // own tracked SHIFT meta-state.
    await page.keyboard.down("KeyA");
    await page.keyboard.down("Shift");
    await clearRecorded(page);
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    expect(await keyEvents(page)).toEqual([
      { code: "KeyA", action: "up", modifiers: 0, character: "a" },
      { code: "ShiftLeft", action: "up", modifiers: 0x1, character: null },
    ]);

    // Release the physical keys after the blur; already-flushed entries must
    // not emit a second flush from tracking.
    await page.keyboard.up("Shift");
    await page.keyboard.up("KeyA");
    expect((await keyEvents(page)).filter((k) => k.code === "KeyA")).toHaveLength(
      2, // the single flush up + the untracked keyup fallback
    );
    expect(pageErrors).toEqual([]);
  });
});
