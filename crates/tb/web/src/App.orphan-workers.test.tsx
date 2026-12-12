import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: () => <div data-testid="terminal" />,
}));

function session(id: number, title: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase: "working",
    repo: "/work/repos/shop",
    queued: false,
    stopped: false,
    closed: false,
    waiting: false,
    state: "working",
    job_id: null,
    scope: null,
    priority: 0,
    branch: null,
    worktree: null,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    ram_mb: null,
    ram_peak_mb: null,
    ram_estimate_mb: null,
    eta: null,
    last_screen: null,
    first_mate: false,
    orchestrator: false,
    parent: null,
    workers: [],
    copy: { focus: null, resume: null },
    ...extra,
  };
}

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

function reply(body: unknown) {
  return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(body) });
}

beforeEach(() => {
  const sessions = [
    session(1, "Live lead", { orchestrator: true, workers: [{ id: 2, title: "Inside", phase: "working", state: "working", stopped: false, waiting: false }] }),
    session(2, "Inside", { parent: { id: 1, title: "Live lead" } }),
    session(3, "Orphan of a done lead", { parent: { id: 9, title: "Done lead" } }),
  ];
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string) => {
      const path = new URL(input, "http://127.0.0.1:7777").pathname;
      if (path === "/api/sessions") return reply(sessions);
      if (path === "/api/status")
        return reply({ running: 2, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      if (path === "/api/groups") return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 2, queued: 0, waiting: 0 }]);
      if (path === "/api/firstmate") return reply({ session: null, updates: [] });
      return reply([]);
    }),
  );
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("workers whose orchestrator is gone", () => {
  it("R1: a worker whose parent is not on the live board shows as its own card; a worker of a live card stays inside it", async () => {
    render(<App />);
    expect(await screen.findByTestId("card-3")).toBeInTheDocument();
    expect(screen.getByTestId("card-1")).toBeInTheDocument();
    expect(screen.queryByTestId("card-2")).toBeNull();
  });
});
