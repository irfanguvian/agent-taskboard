import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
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
    session(13, "First mate", {
      group_id: 2,
      orchestrator: true,
      workers: [{ id: 14, title: "Harbor review", phase: "final", state: "idle", stopped: false, waiting: false, group_id: 5 }],
    }),
    session(14, "Harbor review", { group_id: 5, parent: { id: 13, title: "First mate" } }),
    session(20, "Shop export", { group_id: 1 }),
  ];
  const groups = [
    { id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0, task_sessions: 1, mate_sessions: 0 },
    { id: 2, name: "firstmate", folders: ["/data/firstmate"], running: 1, queued: 0, waiting: 0, task_sessions: 0, mate_sessions: 1 },
    { id: 5, name: "harbor", folders: ["/work/repos/harbor"], running: 0, queued: 0, waiting: 0, task_sessions: 1, mate_sessions: 0 },
  ];
  const panes = [
    { pane: "w1:p1", cwd: "/work/repos/harbor/api", title: "Harbor pane", state: "idle" },
    { pane: "w2:p1", cwd: "/home/me/.herdr/worktrees/harbor/fix-1", title: "Harbor worktree pane", state: "idle" },
    { pane: "w3:p1", cwd: "/work/repos/shop", title: "Shop pane", state: "idle" },
    { pane: "w4:p1", cwd: "/work/repos/harbor-old", title: "Look-alike pane", state: "idle" },
  ];
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string) => {
      const path = new URL(input, "http://127.0.0.1:7777").pathname;
      if (path === "/api/sessions") return reply(sessions);
      if (path === "/api/status")
        return reply({ running: 2, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      if (path === "/api/groups") return reply(groups);
      if (path === "/api/herdr") return reply(panes);
      if (path === "/api/firstmate") return reply({ session: null, updates: [] });
      return reply([]);
    }),
  );
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("group filter", () => {
  it("U25 filter 1: an orchestrator card shows under its workers' group; filter 2: once only, and All is unchanged", async () => {
    render(<App />);
    expect(await screen.findByTestId("card-13")).toBeInTheDocument();
    expect(screen.getByTestId("card-20")).toBeInTheDocument();
    const filter = screen.getByRole("group", { name: "Group filter" });
    await userEvent.click(within(filter).getByRole("button", { name: "harbor" }));
    expect(screen.getAllByTestId("card-13")).toHaveLength(1);
    expect(screen.queryByTestId("card-20")).toBeNull();
    expect(screen.queryByTestId("card-14")).toBeNull();
    await userEvent.click(within(filter).getByRole("button", { name: "shop" }));
    expect(screen.queryByTestId("card-13")).toBeNull();
    expect(screen.getByTestId("card-20")).toBeInTheDocument();
  });

  it("U25 filter 3: From herdr cards follow the filter by folder, herdr worktrees included", async () => {
    render(<App />);
    expect(await screen.findByText("Shop pane")).toBeInTheDocument();
    const filter = screen.getByRole("group", { name: "Group filter" });
    await userEvent.click(within(filter).getByRole("button", { name: "harbor" }));
    expect(screen.getByText("Harbor pane")).toBeInTheDocument();
    expect(screen.getByText("Harbor worktree pane")).toBeInTheDocument();
    expect(screen.queryByText("Shop pane")).toBeNull();
    expect(screen.queryByText("Look-alike pane")).toBeNull();
  });
});
