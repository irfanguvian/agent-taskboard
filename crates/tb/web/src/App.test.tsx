import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

const resumeOne = "cd /work/wt/tb/1-fix-login && claude --dangerously-skip-permissions --resume abc-123";
const resumeOld = "cd /work/wt/tb/4-old-task && claude --dangerously-skip-permissions --resume old-1";

function session(id: number, title: string, group_id: number, phase: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id,
    phase,
    repo: group_id === 1 ? "/work/repos/shop" : "/work/repos/api",
    queued: phase === "backlog",
    waiting: false,
    state: phase === "backlog" ? null : "working",
    job_id: null,
    scope: null,
    branch: `tb/${id}`,
    worktree: `/work/wt/tb/${id}`,
    agent_name: phase === "backlog" ? null : `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    copy: { focus: phase === "backlog" ? null : `herdr agent focus tb-${id}`, resume: null },
    ...extra,
  };
}

let data: { status: Record<string, unknown>; sessions: ReturnType<typeof session>[] };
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
  emit(name: string) {
    for (const listener of this.listeners[name] || []) listener({ data: "sessions" });
  }
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

beforeEach(() => {
  sources = [];
  data = {
    status: { running: 2, queued: 1, waiting: 1, ram_free_percent: 40, max_running: 3 },
    sessions: [
      session(1, "Fix login", 1, "planning", {
        waiting: true,
        claude_session_id: "abc-123",
        claude_session_ids: ["abc-123"],
        branch: "tb/1-fix-login",
        copy: { focus: "herdr agent focus tb-1", resume: resumeOne },
      }),
      session(2, "Add search", 1, "backlog"),
      session(3, "API part", 2, "working"),
      session(4, "Old task", 2, "done", { copy: { focus: "herdr agent focus tb-4", resume: resumeOld } }),
    ],
  };
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7788");
    const group = url.searchParams.get("group");
    const inGroup = (s: { group_id: number }) => !group || s.group_id === Number(group);
    if (init?.method === "POST" && url.pathname === "/api/firstmate") {
      const mate = session(5, "First mate", 1, "planning", { first_mate: true });
      data.sessions.push(mate);
      return reply(mate);
    }
    if (init?.method === "POST") return reply({ ok: true });
    switch (url.pathname) {
      case "/api/status":
        return reply(data.status);
      case "/api/sessions":
        return reply(data.sessions.filter(inGroup));
      case "/api/history":
        return reply(data.sessions.filter((s) => s.phase === "done").filter(inGroup));
      case "/api/groups":
        return reply([
          { id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 1, waiting: 1 },
          { id: 2, name: "api", folders: ["/work/repos/api"], running: 1, queued: 0, waiting: 0 },
        ]);
      case "/api/jobs":
        return reply([]);
      default:
        return reply({ error: "not found" }, 404);
    }
  });
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.title = "";
});

describe("board", () => {
  it("U1 R3: six columns in order and each card sits in its phase column", async () => {
    render(<App />);
    const columns = await screen.findAllByTestId(/^column-/);
    expect(columns.map((c) => c.dataset.testid)).toEqual([
      "column-backlog",
      "column-planning",
      "column-working",
      "column-reviewing",
      "column-final",
      "column-done",
    ]);
    expect(within(screen.getByTestId("column-backlog")).getByRole("heading")).toHaveTextContent("Backlog");
    expect(within(screen.getByTestId("column-done")).getByRole("heading")).toHaveTextContent("Done");
    await waitFor(() => expect(within(screen.getByTestId("column-planning")).getByTestId("card-1")).toBeInTheDocument());
    expect(within(screen.getByTestId("column-backlog")).getByTestId("card-2")).toHaveTextContent("Queued");
    expect(within(screen.getByTestId("column-working")).getByTestId("card-3")).toHaveTextContent("API part");
    expect(within(screen.getByTestId("column-planning")).getByTestId("card-1")).not.toHaveTextContent("Queued");
  });

  it("U2 R7: tab title counts waiting sessions and updates on a live change", async () => {
    render(<App />);
    await waitFor(() => expect(document.title).toBe("(1) Taskboard"));
    data.status = { ...data.status, waiting: 0 };
    data.sessions[0] = { ...data.sessions[0], waiting: false };
    expect(sources.length).toBeGreaterThan(0);
    await act(async () => sources.forEach((s) => s.emit("changed")));
    await waitFor(() => expect(document.title).toBe("Taskboard"));
  });

  it("U5 R7: a waiting card and its group are marked waiting", async () => {
    render(<App />);
    await waitFor(() => expect(screen.getByTestId("card-1")).toHaveAttribute("data-waiting", "true"));
    expect(screen.getByTestId("card-3")).toHaveAttribute("data-waiting", "false");
    expect(screen.getByTestId("group-1")).toHaveAttribute("data-waiting", "true");
    expect(screen.getByTestId("group-2")).toHaveAttribute("data-waiting", "false");
  });
});

describe("detail", () => {
  it("U3 R4: clicking a card opens the detail below the board with the live terminal and exact copy texts", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    const detail = await screen.findByTestId("detail");
    const board = screen.getByTestId("board");
    expect(board.compareDocumentPosition(detail) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(board.contains(detail)).toBe(false);
    expect(within(detail).getByTestId("terminal")).toHaveTextContent("terminal 1");
    expect(within(detail).getByTestId("copy-focus")).toHaveTextContent(/^herdr agent focus tb-1$/);
    expect(within(detail).getByTestId("copy-resume")).toHaveTextContent(resumeOne);
    expect(detail).toHaveTextContent("abc-123");
    expect(detail).toHaveTextContent("tb/1-fix-login");
  });

  it("U6 R12: Done in the detail posts to the done endpoint", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    await user.click(within(await screen.findByTestId("detail")).getByRole("button", { name: "Done" }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        expect.stringContaining("/api/sessions/1/done"),
        expect.objectContaining({ method: "POST" }),
      ),
    );
  });
});

describe("groups and history", () => {
  it("U4 R11: the group rail filters the board and All shows every group", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    expect(screen.getByTestId("group-1")).toHaveTextContent("shop");
    await user.click(screen.getByTestId("group-2"));
    await waitFor(() => expect(screen.queryByTestId("card-1")).not.toBeInTheDocument());
    expect(screen.getByTestId("card-3")).toBeInTheDocument();
    await user.click(screen.getByTestId("group-all"));
    await waitFor(() => expect(screen.getByTestId("card-1")).toBeInTheDocument());
    expect(screen.getByTestId("card-3")).toBeInTheDocument();
  });

  it("U7 R8: history lists done sessions with their resume text", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-history"));
    const row = await screen.findByTestId("history-4");
    expect(row).toHaveTextContent("Old task");
    expect(within(row).getByTestId("copy-resume")).toHaveTextContent(resumeOld);
  });
});

describe("first mate", () => {
  it("U8 R5: the First mate button starts it and opens its detail", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("button", { name: "First mate" }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        expect.stringContaining("/api/firstmate"),
        expect.objectContaining({ method: "POST" }),
      ),
    );
    const detail = await screen.findByTestId("detail");
    await waitFor(() => expect(within(detail).getByText("First mate")).toBeInTheDocument());
    expect(within(detail).getByTestId("terminal")).toHaveTextContent("terminal 5");
  });
});

describe("browser storage", () => {
  it("U9 SEC4: the board keeps nothing in browser storage or cookies", async () => {
    localStorage.clear();
    sessionStorage.clear();
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    await screen.findByTestId("detail");
    await user.click(screen.getByTestId("tab-history"));
    await screen.findByTestId("history-4");
    expect(localStorage.length).toBe(0);
    expect(sessionStorage.length).toBe(0);
    expect(document.cookie).toBe("");
  });
});
