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
  sessions = [
    session(1, "CSV export", "working", {
      orchestrator: true,
      workers: [
        { id: 2, title: "Export API", phase: "working", state: "working", stopped: false, waiting: false },
        { id: 3, title: "Export UI", phase: "final", state: "idle", stopped: false, waiting: false },
      ],
    }),
    session(2, "Export API", "working", { parent: lead, job_id: 7 }),
    session(3, "Export UI", "final", { parent: lead, job_id: 7 }),
    session(4, "First mate", "planning", { first_mate: true, repo: "/data/firstmate" }),
    session(5, "Paused job", "backlog", { orchestrator: true, stopped: true, state: null }),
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
        return reply({ session: sessions[3], updates: [] });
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

describe("orchestrator cards", () => {
  it("U23 O4: the board shows only cards without a parent, with a worker summary; the old First mate is a card; no First mate button or bubble", async () => {
    render(<App />);
    const lead = await screen.findByTestId("card-1");
    expect(within(lead).getByText("2 workers · 1 working · 1 final")).toBeInTheDocument();
    expect(screen.getByTestId("card-4")).toBeInTheDocument();
    expect(screen.getByTestId("card-5")).toBeInTheDocument();
    expect(screen.queryByTestId("card-2")).toBeNull();
    expect(screen.queryByTestId("card-3")).toBeNull();
    expect(screen.queryByRole("button", { name: "First mate" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Chat with First mate" })).toBeNull();
  });

  it("U23 workers: the orchestrator detail lists its workers and its updates; a worker opens with a Back link to the orchestrator", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    let detail = await screen.findByTestId("detail");
    expect(await within(detail).findByText("Part 2 Final")).toBeInTheDocument();
    const workerRow = within(detail).getByTestId("worker-2");
    expect(workerRow).toHaveTextContent("Export API");
    expect(within(detail).getByTestId("worker-3")).toHaveTextContent("Export UI");
    await user.click(workerRow);
    await waitFor(() => expect(within(screen.getByTestId("detail")).getByRole("heading", { name: "Export API" })).toBeInTheDocument());
    detail = screen.getByTestId("detail");
    await user.click(within(detail).getByRole("button", { name: "Back to CSV export" }));
    await waitFor(() => expect(within(screen.getByTestId("detail")).getByRole("heading", { name: "CSV export" })).toBeInTheDocument());
  });

  it("U23 O5: Stop workers and Resume workers act on that orchestrator only", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    const detail = await screen.findByTestId("detail");
    await user.click(within(detail).getByRole("button", { name: "Stop workers" }));
    await waitFor(() => expect(posted("/api/sessions/1/stop-workers")).toHaveLength(1));
    await user.click(within(detail).getByRole("button", { name: "Resume workers" }));
    await waitFor(() => expect(posted("/api/sessions/1/resume-workers")).toHaveLength(1));
    expect(posted("/api/stop-all")).toHaveLength(0);
  });

  it("U23 O1: the New sheet files an orchestrator", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("button", { name: "New" }));
    const dialog = await screen.findByRole("dialog", { name: "New" });
    await user.type(within(dialog).getByLabelText("Title"), "PDF export");
    await user.type(within(dialog).getByLabelText("Repo folder"), "/work/repos/shop");
    await user.type(within(dialog).getByLabelText("Prompt"), "Add PDF export");
    await user.click(within(dialog).getByRole("button", { name: "Create session" }));
    await waitFor(() => expect(posted("/api/sessions")).toHaveLength(1));
    const init = posted("/api/sessions")[0][1] as { body: string };
    expect(JSON.parse(init.body)).toEqual({ title: "PDF export", repo: "/work/repos/shop", prompt: "Add PDF export", orchestrator: true });
  });

  it("U23 reopen: clicking a stopped orchestrator card resumes it and opens it", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-5"));
    await waitFor(() => expect(posted("/api/sessions/5/resume")).toHaveLength(1));
    expect(await screen.findByTestId("detail")).toBeInTheDocument();
  });
});
