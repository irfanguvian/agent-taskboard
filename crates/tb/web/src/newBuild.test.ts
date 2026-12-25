import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { switchToNewBuild } from "./newBuild";

const pageWith = (script: string) => `<html><head><script type="module" crossorigin src="/assets/${script}"></script></head></html>`;
const reload = vi.fn();
let served: string;

beforeEach(() => {
  vi.useFakeTimers();
  reload.mockClear();
  served = "index-new.js";
  document.head.innerHTML = pageWith("index-old.js");
  document.body.innerHTML = '<textarea aria-label="box"></textarea><input type="checkbox" value="on" />';
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.resolve({ ok: true, text: () => Promise.resolve(pageWith(served)) })),
  );
});

afterEach(() => {
  document.head.innerHTML = "";
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("a new version of the board", () => {
  it("H25: an open page loads a new version once, and stays when the version is the same", async () => {
    await switchToNewBuild(reload);
    expect(reload).toHaveBeenCalledTimes(1);
    served = "index-old.js";
    await switchToNewBuild(reload);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("H25: it waits while a field has words or a sheet is open", async () => {
    const box = document.querySelector("textarea")!;
    box.value = "half a prompt";
    await switchToNewBuild(reload);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reload).not.toHaveBeenCalled();
    box.value = "";
    const sheet = document.createElement("div");
    sheet.setAttribute("role", "dialog");
    document.body.append(sheet);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reload).not.toHaveBeenCalled();
    sheet.remove();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("H25: a board that does not answer changes nothing", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new Error("off"))));
    await switchToNewBuild(reload);
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve({ ok: false, text: () => Promise.resolve("busy") })));
    await switchToNewBuild(reload);
    expect(reload).not.toHaveBeenCalled();
  });
});
