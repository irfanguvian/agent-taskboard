import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number; pane?: string }) => (
    <div data-testid="terminal">terminal {props.pane ?? props.sessionId}</div>
  ),
}));

function session(id: number, title: string, phase: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase,
    repo: "/work/repos/shop",
    queued: phase === "backlog",
    stopped: false,
    closed: phase === "done",
    waiting: false,
    state: phase === "backlog" || phase === "done" ? null : "working",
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
    last_screen: null,
    ended_at: phase === "done" ? NOW - 600 : null,
    copy: { focus: null, resume: null },
    ...extra,
  };
}

const NOW = Math.floor(Date.now() / 1000);

let sessions: ReturnType<typeof session>[];
let updates: { text: string; at: number; author: string }[];
let mateState: string;
let failMessage: boolean;
let failReopen: boolean;
let fetchMock: ReturnType<typeof vi.fn>;

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function posted(path: string) {
  return fetchMock.mock.calls.filter((call: unknown[]) => {
    const [input, init] = call as [string, { method?: string; body?: string } | undefined];
    return Boolean(init?.method && init.method !== "GET") && new URL(input, "http://127.0.0.1:7777").pathname === path;
  });
}

beforeEach(() => {
  localStorage.clear();
  mateState = "idle";
  failMessage = false;
  failReopen = false;
  updates = [
    { text: "older note", at: NOW - 120, author: "mate" },
    { text: "Part 2 is Final", at: NOW - 60, author: "mate" },
  ];
  sessions = [
    session(1, "Fix login", "working"),
    session(4, "Old task", "done", {
      pages: [
        { id: 11, path: "/tmp/plan.html", state: "saved", touched_at: NOW - 900, verdict: false },
        { id: 12, path: "/tmp/verdict.html", state: "saved", touched_at: NOW - 700, verdict: true },
      ],
    }),
    session(5, "First mate", "planning", { first_mate: true }),
    session(7, "Docs cleanup", "done"),
  ];
  fetchMock = vi.fn((input: string, init?: { method?: string; body?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    if (init?.method === "POST" && url.pathname === "/api/firstmate/message") {
      if (failMessage) return reply({ error: "herdr agent prompt failed" }, 500);
      return reply(sessions[2]);
    }
    const reopen = url.pathname.match(/^\/api\/sessions\/(\d+)\/reopen$/);
    if (init?.method === "POST" && reopen) {
      if (failReopen) return reply({ error: "session is not done" }, 400);
      const id = Number(reopen[1]);
      sessions = sessions.map((s) => (s.id === id ? { ...s, phase: "backlog", queued: true, ended_at: null } : s));
      return reply(sessions.find((s) => s.id === id));
    }
    if (init?.method === "POST" && url.pathname === "/api/history/delete") {
      const ids: number[] = JSON.parse(init.body ?? "{}").ids;
      sessions = sessions.filter((s) => !ids.includes(s.id));
      return reply({ deleted: ids });
    }
    if (init?.method && init.method !== "GET") return reply({ ok: true });
    switch (url.pathname) {
      case "/api/status":
        return reply({
          running: 1,
          queued: 0,
          waiting: 0,
          ram_free_percent: 40,
          max_running: 3,
          min_free_percent: 25,
          sessions_ram_mb: 0,
          ram_estimate_mb: 1000,
        });
      case "/api/sessions":
        return reply(sessions);
      case "/api/history":
        return reply(sessions.filter((s) => s.phase === "done"));
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0 }]);
      case "/api/jobs":
        return reply([]);
      case "/api/firstmate":
        return reply({ session: { ...sessions.find((s) => s.id === 5), state: mateState }, updates: [...updates].reverse() });
      case "/api/reminders":
        return reply([]);
      case "/api/herdr":
        return reply([{ pane: "w9:p1", cwd: "/work/mine", title: "My work", state: "blocked" }]);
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

describe("Resume from History", () => {
  async function openHistory() {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("tab", { name: "History" }));
    await screen.findByTestId("history-4");
    return user;
  }

  it("H1: Resume on a row reopens the ticket, the row leaves History and no drawer opens", async () => {
    const user = await openHistory();
    await user.click(within(screen.getByTestId("history-4")).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(posted("/api/sessions/4/reopen").length).toBe(1));
    await waitFor(() => expect(screen.queryByTestId("history-4")).toBeNull());
    expect(screen.getByTestId("history-7")).toBeInTheDocument();
    expect(screen.queryByTestId("detail")).toBeNull();
  });

  it("H1: a refused Resume shows the server error and keeps the row", async () => {
    failReopen = true;
    const user = await openHistory();
    await user.click(within(screen.getByTestId("history-4")).getByRole("button", { name: "Resume" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("session is not done");
    expect(screen.getByTestId("history-4")).toBeInTheDocument();
  });

  it("H1: a First mate row has no Resume button", async () => {
    sessions.push(session(9, "Old mate", "done", { first_mate: true }));
    await openHistory();
    const row = await screen.findByTestId("history-9");
    expect(within(row).queryByRole("button", { name: "Resume" })).toBeNull();
  });

  it("H2: the drawer of a Done ticket has Resume too", async () => {
    const user = await openHistory();
    await user.click(within(screen.getByTestId("history-7")).getByText("Docs cleanup"));
    const drawer = await screen.findByTestId("detail");
    await user.click(within(drawer).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(posted("/api/sessions/7/reopen").length).toBe(1));
  });
});
