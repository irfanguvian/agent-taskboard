import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

const BASE = "http://127.0.0.1:7777";

function session(id: number, title: string, group_id: number, phase: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id,
    phase,
    repo: "/work/repos/shop",
    queued: phase === "backlog",
    stopped: false,
    closed: false,
    waiting: false,
    state: phase === "backlog" ? null : "working",
    job_id: null,
    scope: null,
    priority: 0,
    branch: `tb/${id}`,
    worktree: `/work/wt/tb/${id}`,
    agent_name: phase === "backlog" ? null : `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    ram_mb: null,
    ram_peak_mb: null,
    ram_estimate_mb: null,
    eta: null,
    last_screen: null as string | null,
    copy: { focus: null, resume: null },
    ...extra,
  };
}

let sessions: ReturnType<typeof session>[];
let fetchMock: ReturnType<typeof vi.fn>;
let sources: FakeEventSource[];

class FakeEventSource {
  listeners: Record<string, ((event: { data: string }) => void)[]> = {};
  constructor(public url: string) {
    sources.push(this);
  }
  addEventListener(name: string, listener: (event: { data: string }) => void) {
    (this.listeners[name] ||= []).push(listener);
  }
  removeEventListener() {}
  close() {}
  emit(data: string) {
    for (const listener of this.listeners.changed || []) listener({ data });
  }
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function loaded(): string[] {
  return fetchMock.mock.calls
    .filter((call: unknown[]) => !(call[1] as { method?: string } | undefined)?.method)
    .map((call: unknown[]) => {
      const url = new URL(call[0] as string, BASE);
      return url.pathname + url.search;
    });
}

function loadsOf(path: string): number {
  return loaded().filter((url) => url.split("?")[0] === path).length;
}

async function pause(milliseconds: number) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, milliseconds));
  });
}

async function emit(...topics: string[]) {
  await act(async () => {
    for (const topic of topics) sources.forEach((source) => source.emit(topic));
  });
}

async function renderLoadedBoard() {
  render(<App />);
  await screen.findByTestId("card-1");
  await waitFor(() => {
    expect(loadsOf("/api/herdr")).toBe(1);
    expect(loadsOf("/api/reminders")).toBe(1);
    expect(loadsOf("/api/firstmate")).toBe(1);
    expect(loadsOf("/api/jobs")).toBe(1);
  });
  fetchMock.mockClear();
}

beforeEach(() => {
  sources = [];
  sessions = [
    session(1, "Fix login", 1, "working"),
    session(2, "Add search", 1, "backlog"),
    session(8, "Old mate", 3, "done", { first_mate: true, closed: true }),
  ];
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, BASE);
    if (init?.method && init.method !== "GET") return reply({ ok: true });
    const isLive = url.searchParams.get("live") === "1";
    const byId = url.pathname.match(/^\/api\/sessions\/(\d+)$/);
    if (byId) {
      const found = sessions.find((one) => one.id === Number(byId[1]));
      return found ? reply(found) : reply({ error: "not found" }, 404);
    }
    switch (url.pathname) {
      case "/api/status":
        return reply({
          running: 1,
          queued: 1,
          waiting: 0,
          ram_free_percent: 40,
          max_running: 3,
          min_free_percent: 25,
          sessions_ram_mb: 0,
          ram_estimate_mb: 1000,
        });
      case "/api/sessions":
        return reply(isLive ? sessions.filter((one) => one.phase !== "done") : sessions);
      case "/api/history":
        return reply(sessions.filter((one) => one.phase === "done"));
      case "/api/groups":
        return reply([
          { id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 1, waiting: 0, task_sessions: 2, mate_sessions: 0 },
          { id: 3, name: "firstmate", folders: ["/data/firstmate"], running: 0, queued: 0, waiting: 0, task_sessions: 0, mate_sessions: 1 },
        ]);
      case "/api/jobs":
        return reply([]);
      case "/api/firstmate":
        return reply({ session: null, updates: [] });
      case "/api/reminders":
        return reply([]);
      case "/api/herdr":
        return reply([{ pane: "w9:p1", cwd: "/work/mine", title: "My work", state: "idle" }]);
      default:
        return reply({ error: "not found" }, 404);
    }
  });
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("board refresh", () => {
  it.each([
    ["herdr", "/api/herdr"],
    ["reminders", "/api/reminders"],
    ["updates", "/api/firstmate"],
  ])("U23 G1: a %s event reloads only %s", async (topic, path) => {
    await renderLoadedBoard();
    await emit(topic);
    await waitFor(() => expect(loadsOf(path)).toBe(1));
    await pause(250);
    expect(loaded()).toEqual([path]);
  });

  it("U23 G1: a topic the board does not know reloads everything", async () => {
    await renderLoadedBoard();
    await emit("something-new");
    await waitFor(() => {
      expect(loadsOf("/api/sessions")).toBe(1);
      expect(loadsOf("/api/herdr")).toBe(1);
      expect(loadsOf("/api/reminders")).toBe(1);
    });
  });

  it("U24 G1: five session events in a burst make one reload, without the pane list or the reminders", async () => {
    await renderLoadedBoard();
    await emit("sessions", "sessions", "sessions", "sessions", "sessions");
    await waitFor(() => expect(loadsOf("/api/sessions")).toBe(1));
    await pause(250);
    expect(loadsOf("/api/sessions")).toBe(1);
    expect(loadsOf("/api/status")).toBe(1);
    expect(loadsOf("/api/groups")).toBe(1);
    expect(loadsOf("/api/jobs")).toBe(1);
    expect(loadsOf("/api/firstmate")).toBe(1);
    expect(loadsOf("/api/herdr")).toBe(0);
    expect(loadsOf("/api/reminders")).toBe(0);
  });

  it("U25 G3: the board asks for live sessions and live jobs, and no group has a filter chip", async () => {
    render(<App />);
    await screen.findByTestId("card-1");
    await waitFor(() => expect(loadsOf("/api/jobs")).toBe(1));
    expect(loaded().filter((url) => url.startsWith("/api/sessions"))).toEqual(["/api/sessions?live=1"]);
    expect(loaded().filter((url) => url.startsWith("/api/jobs"))).toEqual(["/api/jobs?live=1"]);
    expect(screen.queryByTestId("group-1")).not.toBeInTheDocument();
    expect(screen.queryByTestId("group-3")).not.toBeInTheDocument();
  });

  it("U26 G3: an open session that left the live list is read by its id and shows its saved screen", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    const detail = await screen.findByTestId("detail");
    sessions[0] = { ...sessions[0], phase: "done", closed: true, last_screen: "Verdict: PASS 12/12" };
    await emit("sessions");
    await waitFor(() => expect(within(detail).getByTestId("last-screen")).toHaveTextContent("Verdict: PASS 12/12"));
    expect(loadsOf("/api/sessions/1")).toBeGreaterThan(0);
    expect(screen.queryByTestId("card-1")).not.toBeInTheDocument();
  });

  it("U23 G1: a groups event reloads the board part only", async () => {
    await renderLoadedBoard();
    await emit("groups");
    await waitFor(() => expect(loadsOf("/api/groups")).toBe(1));
    await pause(250);
    expect(loaded().sort()).toEqual(["/api/groups", "/api/jobs?live=1", "/api/sessions?live=1", "/api/status"]);
  });

  it("U27 G1: a pane reload during a slow board load keeps both results, the pane on Home and the card on the board", async () => {
    const user = userEvent.setup();
    await renderLoadedBoard();
    const answer = fetchMock.getMockImplementation() as (input: string, init?: { method?: string }) => Promise<unknown>;
    let releaseSessions = () => {};
    const held = new Promise<void>((resolve) => {
      releaseSessions = resolve;
    });
    fetchMock.mockImplementation((input: string, init?: { method?: string }) => {
      const url = new URL(input, BASE);
      if (url.pathname === "/api/sessions") return held.then(() => answer(input, init));
      if (url.pathname === "/api/herdr") return reply([{ pane: "w9:p1", cwd: "/work/mine", title: "Second title", state: "idle" }]);
      return answer(input, init);
    });
    await emit("sessions");
    await waitFor(() => expect(loadsOf("/api/sessions")).toBe(1));
    await emit("herdr");
    await user.click(screen.getByTestId("tab-home"));
    expect(await screen.findByText("Second title")).toBeInTheDocument();
    sessions.push(session(3, "Late card", 1, "planning"));
    await act(async () => releaseSessions());
    expect(screen.getByText("Second title")).toBeInTheDocument();
    await user.click(screen.getByTestId("tab-board"));
    expect(await screen.findByTestId("card-3")).toBeInTheDocument();
  });
});
