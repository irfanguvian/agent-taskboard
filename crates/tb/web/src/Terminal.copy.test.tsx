import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Terminal from "./Terminal";

const xterm = vi.hoisted(() => ({ selection: "", tracking: "any", presses: [] as string[], clear: vi.fn() }));

vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 100;
    rows = 30;
    element?: HTMLElement;
    get modes() {
      return { mouseTrackingMode: xterm.tracking };
    }
    loadAddon() {}
    open(host: HTMLElement) {
      const element = document.createElement("div");
      element.className = "xterm";
      element.append(document.createElement("textarea"));
      element.addEventListener("mousedown", (event) => {
        xterm.presses.push(event.altKey || event.shiftKey ? "select" : "agent");
      });
      host.append(element);
      this.element = element;
    }
    getSelection() {
      return xterm.selection;
    }
    clearSelection() {
      xterm.clear();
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

const writeText = vi.fn();

beforeEach(() => {
  xterm.selection = "";
  xterm.tracking = "any";
  xterm.presses = [];
  xterm.clear.mockReset();
  writeText.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, platform: "MacIntel", clipboard: { writeText } });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});

afterEach(() => vi.unstubAllGlobals());

async function dragOver(text: string) {
  const { container } = render(<Terminal sessionId={1} />);
  fireEvent.mouseDown(container.querySelector(".xterm")!);
  xterm.selection = text;
  await act(async () => void fireEvent.mouseUp(document.body));
}

it("a drag selects even when the agent asked for the mouse, and letting go copies it without padding", async () => {
  await dragOver("cargo test   \n  2 passed  ");
  expect(xterm.presses).toEqual(["select"]);
  expect(writeText).toHaveBeenCalledExactlyOnceWith("cargo test\n  2 passed");
  expect(screen.getByRole("status")).toHaveTextContent("Copied");
  expect(xterm.clear).toHaveBeenCalled();
});

it("a click without a drag still reaches the agent and leaves the clipboard alone", async () => {
  await dragOver("");
  expect(xterm.presses).toEqual(["select", "agent"]);
  expect(writeText).not.toHaveBeenCalled();
});

it("a refused clipboard never says Copied", async () => {
  writeText.mockRejectedValue(new Error("denied"));
  await dragOver("cargo test");
  expect(writeText).toHaveBeenCalledOnce();
  expect(screen.queryByRole("status")).toBeNull();
});
