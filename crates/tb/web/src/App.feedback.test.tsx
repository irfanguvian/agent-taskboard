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

function bodyOf(path: string) {
  const calls = posted(path);
  expect(calls.length).toBeGreaterThan(0);
  const init = calls[calls.length - 1][1] as { body?: string };
  return init.body ? JSON.parse(init.body) : undefined;
}

beforeEach(() => {
  localStorage.clear();
  mateState = "idle";
  failMessage = false;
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

describe("History delete and verdicts", () => {
  async function openHistory() {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("tab", { name: "History" }));
    await screen.findByTestId("history-4");
    return user;
  }

  it("U21 F9: tick two rows, Delete 2, confirm posts both ids and the rows go", async () => {
    const user = await openHistory();
    await user.click(screen.getByRole("checkbox", { name: "Select Old task" }));
    await user.click(screen.getByRole("checkbox", { name: "Select Docs cleanup" }));
    await user.click(screen.getByRole("button", { name: "Delete 2" }));
    const confirm = await screen.findByRole("dialog", { name: "Delete sessions" });
    expect(confirm).toHaveTextContent("Delete 2 sessions? This can't be undone.");
    await user.click(within(confirm).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(bodyOf("/api/history/delete")).toEqual({ ids: [4, 7] }));
    await waitFor(() => expect(screen.queryByTestId("history-4")).toBeNull());
    expect(screen.queryByTestId("history-7")).toBeNull();
  });

  it("U21 F9: Select all ticks every row; Cancel sends nothing", async () => {
    const user = await openHistory();
    await user.click(screen.getByRole("checkbox", { name: "Select all" }));
    expect(screen.getByRole("checkbox", { name: "Select Old task" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Select Docs cleanup" })).toBeChecked();
    await user.click(screen.getByRole("button", { name: "Delete 2" }));
    const confirm = await screen.findByRole("dialog", { name: "Delete sessions" });
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(posted("/api/history/delete").length).toBe(0);
  });

  it("U21 F9: a row with a verdict page links to the saved copy", async () => {
    await openHistory();
    const row = screen.getByTestId("history-4");
    expect(within(row).getByRole("link", { name: "Verdict" })).toHaveAttribute("href", "/api/pages/12");
    expect(within(screen.getByTestId("history-7")).queryByRole("link", { name: "Verdict" })).toBeNull();
  });
});

describe("From herdr", () => {
  it("U22 F9: your herdr panes show with title, folder and state; a pane opens a sheet with its terminal and a send box", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-home"));
    const section = await screen.findByRole("region", { name: "Running" });
    const pane = await within(section).findByTestId("pane-w9:p1");
    expect(pane).toHaveTextContent("My work");
    expect(pane).toHaveTextContent("/work/mine");
    expect(pane).toHaveTextContent("Waiting");
    await user.click(pane);
    const sheet = await screen.findByRole("dialog", { name: "My work" });
    expect(within(sheet).getByTestId("terminal")).toHaveTextContent("terminal w9:p1");
    await user.type(within(sheet).getByLabelText("Message"), "keep going{Enter}");
    await waitFor(() => expect(bodyOf("/api/herdr/send")).toEqual({ pane: "w9:p1", text: "keep going" }));
  });
});
