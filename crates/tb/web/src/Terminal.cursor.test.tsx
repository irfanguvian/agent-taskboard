import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Terminal from "./Terminal";

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 100;
    rows = 30;
    loadAddon() {}
    open(host: HTMLElement) {
      host.append(document.createElement("textarea"));
    }
    write() {}
    dispose() {}
    onData() {
      return { dispose() {} };
    }
    onBinary() {
      return { dispose() {} };
    }
    onResize() {
      return { dispose() {} };
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

let resized: () => void;
let width: number;

beforeEach(() => {
  width = 0;
  vi.stubGlobal(
    "WebSocket",
    class {
      static OPEN = 1;
      close() {}
    },
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resized = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(() => width);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(() => width);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("T1: the cursor goes into the terminal each time it is shown, and a new size leaves the cursor where it is", () => {
  const { container } = render(
    <>
      <button type="button">Overview</button>
      <Terminal sessionId={1} />
    </>,
  );
  const button = container.querySelector("button")!;
  const field = container.querySelector("textarea")!;
  const show = (size: number) => act(() => ((width = size), resized()));
  button.focus();
  expect(button).toHaveFocus();
  show(800);
  expect(field).toHaveFocus();
  button.focus();
  show(900);
  expect(button).toHaveFocus();
  show(0);
  show(900);
  expect(field).toHaveFocus();
});
