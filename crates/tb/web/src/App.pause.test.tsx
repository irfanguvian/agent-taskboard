import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

function session(id: number, title: string, phase: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase,
    repo: "/work/repos/shop",
    queued: false,
    stopped: false,
    closed: false,
    waiting: false,
    state: "working",
    job_id: null,
    scope: null,
    priority: 0,
    branch: `tb/${id}`,
    worktree: `/work/wt/tb/${id}`,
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
    copy: { focus: `herdr agent focus tb-${id}`, resume: null },
    ...extra,
  };
}

const NOW = Math.floor(Date.now() / 1000);
let sessions: ReturnType<typeof session>[];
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
    const [input, init] = call as [string, { method?: string } | undefined];
    return Boolean(init?.method && init.method !== "GET") && new URL(input, "http://127.0.0.1:7777").pathname === path;
  });
}

beforeEach(() => {
  const lead = { id: 1, title: "CSV export" };
  const pausedAt = { paused: true, paused_at: NOW, paused_phase: "working" };
  sessions = [
    session(1, "CSV export", "working", {
      orchestrator: true,
      workers: [{ id: 2, title: "Export API", phase: "backlog", state: null, stopped: true, paused: true, waiting: false }],
    }),
    session(2, "Export API", "backlog", { parent: lead, stopped: true, state: null, pause_note: null, ...pausedAt }),
    session(4, "First mate", "planning", { first_mate: true }),
    session(5, "Vendor form", "backlog", {
      orchestrator: true,
      stopped: true,
      closed: true,
      state: null,
      last_screen: "last words",
      pause_note: "vendor reply",
      ...pausedAt,
    }),
  ];
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    if (init?.method && init.method !== "GET") return reply({ ok: true, id: 9 });
    const one = url.pathname.match(/^\/api\/sessions\/(\d+)$/);
    if (one) return reply(sessions.find((s) => s.id === Number(one[1])) ?? { error: "not found" }, 200);
    if (url.pathname === "/api/sessions/1/updates") return reply([{ text: "Part 2 Final", at: NOW }]);
    if (/^\/api\/sessions\/\d+\/updates$/.test(url.pathname)) return reply([]);
    switch (url.pathname) {
      case "/api/status":
        return reply({ running: 2, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      case "/api/sessions":
        return reply(sessions.filter((s) => s.phase !== "done"));
      case "/api/history":
        return reply([]);
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0, task_sessions: 4, mate_sessions: 1 }]);
      case "/api/jobs":
        return reply([{ id: 7, title: "Export", repo: "", parts_total: 2, parts_final: 1, sessions: [2, 3] }]);
      case "/api/firstmate":
        return reply({ session: sessions[2], updates: [] });
      case "/api/reminders":
        return reply([]);
      default:
        return reply([], 200);
    }
  });
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("paused tickets", () => {
  it("U26 pause: the ticket has Pause in place of Stop and sends what it waits for", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(await screen.findByTestId("card-1")).getByText("CSV export"));
    const detail = await screen.findByTestId("detail");
    expect(within(detail).queryByRole("button", { name: "Stop" })).toBeNull();
    await user.click(within(detail).getByRole("button", { name: "Pause" }));
    expect(posted("/api/sessions/1/pause")).toHaveLength(0);
    await user.type(within(detail).getByLabelText("Waiting for"), "vendor reply");
    await user.click(within(detail).getByRole("button", { name: "Pause Ticket" }));
    await waitFor(() => expect(posted("/api/sessions/1/pause")).toHaveLength(1));
    const init = posted("/api/sessions/1/pause")[0][1] as { body: string };
    expect(JSON.parse(init.body)).toEqual({ note: "vendor reply" });
    await waitFor(() => expect(within(detail).queryByLabelText("Waiting for")).toBeNull());
  });

  it("U26 card: a paused ticket tells what it waits for and where it was", async () => {
    render(<App />);
    const card = await screen.findByTestId("card-5");
    expect(within(card).getByText("Paused")).toBeInTheDocument();
    expect(card).toHaveTextContent("waiting for: vendor reply");
    expect(card).toHaveTextContent("was Working");
    expect(within(screen.getByTestId("column-backlog")).getByTestId("card-5")).toBe(card);
  });

  it("U26 open: a click on a paused orchestrator only opens it", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(await screen.findByTestId("card-5")).getByText("Vendor form"));
    const detail = await screen.findByTestId("detail");
    expect(detail).toHaveTextContent("tb resume 5");
    expect(detail).toHaveTextContent("vendor reply");
    expect(within(detail).getByTestId("last-screen")).toHaveTextContent("last words");
    expect(posted("/api/sessions/5/resume")).toHaveLength(0);
  });

  it("U26 resume: the button on the card resumes it and does not open it", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(await screen.findByTestId("card-5")).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(posted("/api/sessions/5/resume")).toHaveLength(1));
    expect(screen.queryByTestId("detail")).toBeNull();
  });

  it("U26 worker: a paused worker says Paused in the rail", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(await screen.findByTestId("card-1")).getByText("CSV export"));
    expect(within(await screen.findByTestId("detail")).getByTestId("worker-2")).toHaveTextContent("Paused");
  });
});
