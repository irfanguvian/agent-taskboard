import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

function session(id: number, title: string, group_id: number, phase: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id,
    phase,
    repo: group_id === 1 ? "/work/repos/shop" : "/work/repos/api",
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
    last_screen: null,
    copy: { focus: phase === "backlog" ? null : `herdr agent focus tb-${id}`, resume: null },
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
  sessions = [
    session(1, "Fix login", 1, "working", { job_id: 7, ram_mb: 1126, eta: { at: NOW + 3600, guess: false } }),
    session(2, "Add search", 1, "backlog", { ram_estimate_mb: 1000 }),
    session(3, "API part", 2, "working", { ram_mb: 640, eta: { at: NOW + 7200, guess: true } }),
    session(4, "Old task", 2, "done", { closed: true, last_screen: "Verdict: PASS 12/12" }),
    session(5, "First mate", 1, "planning", { first_mate: true }),
    session(6, "Paused", 1, "backlog", { queued: false, stopped: true }),
  ];
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    const group = url.searchParams.get("group");
    const inGroup = (s: { group_id: number }) => !group || s.group_id === Number(group);
    if (init?.method === "POST" && url.pathname === "/api/firstmate") return reply(sessions[4]);
    if (init?.method && init.method !== "GET") return reply({ ok: true });
    switch (url.pathname) {
      case "/api/status":
        return reply({
          running: 2,
          queued: 1,
          waiting: 0,
          ram_free_percent: 40,
          max_running: 3,
          min_free_percent: 25,
          sessions_ram_mb: 1766,
          ram_estimate_mb: 1000,
        });
      case "/api/sessions":
        return reply(sessions.filter(inGroup));
      case "/api/history":
        return reply(sessions.filter((s) => s.phase === "done").filter(inGroup));
      case "/api/groups":
        return reply([
          { id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 1, waiting: 0 },
          { id: 2, name: "api", folders: ["/work/repos/api"], running: 1, queued: 0, waiting: 0 },
        ]);
      case "/api/jobs":
        return reply([{ id: 7, title: "Sprint", repo: "", parts_total: 2, parts_final: 1, sessions: [1, 3] }]);
      case "/api/firstmate":
        return reply({ session: sessions[4], updates: [{ text: "Part 2 is Final", at: NOW }, { text: "older", at: NOW - 60 }] });
      case "/api/reminders":
        return reply([
          { id: 1, text: "Push harbor branch", due: "2026-12-09", session_id: 1, session_title: "Fix login", created_at: NOW },
          { id: 2, text: "Ask the team", due: null, session_id: null, session_title: null, created_at: NOW },
        ]);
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

async function openCard(id: number) {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId(`card-${id}`));
  return { user, detail: await screen.findByTestId("detail") };
}

describe("v2.1 board", () => {
  it("U10 E1: the job shows as a wrapping text line, not a pill", async () => {
    render(<App />);
    const card = await screen.findByTestId("card-1");
    const line = await within(card).findByTestId("job-line");
    expect(line).toHaveTextContent("Sprint 1/2");
    expect(line.classList.contains("pill")).toBe(false);
    expect(within(card).getByText("Fix login").classList.contains("pill")).toBe(false);
  });

  it("U11 E4: the toolbar has no group chips and rename lives in a Groups dialog", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    expect(screen.queryByRole("complementary", { name: "Groups" })).toBeNull();
    const toolbar = screen.getByTestId("toolbar");
    for (const id of ["group-all", "group-1", "group-2"]) expect(within(toolbar).queryByTestId(id)).toBeNull();
    await user.click(within(toolbar).getByRole("button", { name: "Edit groups" }));
    const dialog = await screen.findByRole("dialog", { name: "Groups" });
    const field = within(dialog).getByLabelText("Rename shop");
    await user.clear(field);
    await user.type(field, "Shop stack");
    await user.click(within(dialog).getByRole("button", { name: "Save shop" }));
    await waitFor(() => expect(bodyOf("/api/groups/1")).toEqual({ name: "Shop stack" }));
  });

  it("U12 E9: a card opens a bottom sheet dialog that closes by Esc, Close and the scrim", async () => {
    const { user, detail } = await openCard(1);
    expect(detail).toHaveAttribute("role", "dialog");
    expect(screen.getByTestId("board").contains(detail)).toBe(false);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByTestId("detail")).toBeNull());
    await user.click(screen.getByTestId("card-1"));
    await user.click(within(await screen.findByTestId("detail")).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByTestId("detail")).toBeNull());
    await user.click(screen.getByTestId("card-1"));
    await screen.findByTestId("detail");
    await user.click(screen.getByTestId("sheet-scrim"));
    await waitFor(() => expect(screen.queryByTestId("detail")).toBeNull());
  });

  it("U13 E5: one New button files a session; the First mate plan switch is gone (actions go through the First mate button)", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    expect(screen.queryByRole("button", { name: "New session" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "New" }));
    let dialog = await screen.findByRole("dialog", { name: "New" });
    await user.type(within(dialog).getByLabelText("Title"), "Fix login");
    await user.type(within(dialog).getByLabelText("Repo folder"), "/work/repos/shop");
    await user.type(within(dialog).getByLabelText("Prompt"), "Make it work");
    await user.click(within(dialog).getByRole("button", { name: "Create session" }));
    await waitFor(() =>
      expect(bodyOf("/api/sessions")).toEqual({ title: "Fix login", repo: "/work/repos/shop", prompt: "Make it work", orchestrator: true }),
    );

    await user.click(screen.getByRole("button", { name: "New" }));
    dialog = await screen.findByRole("dialog", { name: "New" });
    expect(within(dialog).queryByRole("switch", { name: "Let First mate plan it" })).toBeNull();
    expect(within(dialog).getByLabelText("Title")).toBeInTheDocument();
    expect(within(dialog).getByLabelText("Repo folder")).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Send to First mate" })).toBeNull();
  });

  it("U15 E7 E8: cards show RAM and finish time, the toolbar shows session RAM", async () => {
    render(<App />);
    const one = await screen.findByTestId("card-1");
    expect(one).toHaveTextContent("1.1 GB");
    expect(one.textContent).toMatch(/done ~\d{2}:\d{2}/);
    expect(one).not.toHaveTextContent("guess");
    const three = screen.getByTestId("card-3");
    expect(three).toHaveTextContent("640 MB");
    expect(three.textContent).toMatch(/done ~\d{2}:\d{2}/);
    expect(three).toHaveTextContent("guess");
    expect(screen.getByTestId("card-2")).toHaveTextContent("~1.0 GB");
    await waitFor(() => expect(screen.getByTestId("toolbar")).toHaveTextContent("sessions 1.7 GB"));
  });

  it("U16 E3: a closed session shows its last screen read-only, without terminal or message box", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-history"));
    await user.click(await screen.findByTestId("history-4"));
    const detail = await screen.findByTestId("detail");
    expect(within(detail).getByTestId("last-screen")).toHaveTextContent("Verdict: PASS 12/12");
    expect(within(detail).queryByTestId("terminal")).toBeNull();
    expect(within(detail).queryByLabelText("Message to the session")).toBeNull();
  });

  it("U17 E10: Home lists the due reminders read-only with a Clear tick, and the Reminders tab is gone", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-home"));
    expect(screen.queryByTestId("tab-reminders")).toBeNull();
    const first = await screen.findByTestId("reminder-1");
    expect(first).toHaveTextContent("Push harbor branch");
    expect(first).toHaveTextContent("2026-12-09");
    expect(first).toHaveTextContent("Fix login");
    expect(screen.getByTestId("reminder-2")).toHaveTextContent("Ask the team");
    const reminders = screen.getByRole("region", { name: "Reminders" });
    expect(within(reminders).queryByRole("textbox")).toBeNull();
    await user.click(within(first).getByRole("button", { name: "Clear" }));
    await waitFor(() => expect(posted("/api/reminders/1/clear").length).toBe(1));
  });

  it("U18 parity: Pause, Resume and Move to top reach the API (Stop all moved to Stop workers, U23)", async () => {
    const { user, detail } = await openCard(1);
    await user.click(within(detail).getByRole("button", { name: "Pause" }));
    await user.click(within(detail).getByRole("button", { name: "Pause Ticket" }));
    await waitFor(() => expect(posted("/api/sessions/1/pause").length).toBe(1));
    await user.click(within(detail).getByRole("button", { name: "Close" }));

    await user.click(screen.getByTestId("card-6"));
    await user.click(within(await screen.findByTestId("detail")).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(posted("/api/sessions/6/resume").length).toBe(1));
    await user.click(within(screen.getByTestId("detail")).getByRole("button", { name: "Close" }));

    await user.click(screen.getByTestId("card-2"));
    await user.click(within(await screen.findByTestId("detail")).getByRole("button", { name: "Move to top" }));
    await waitFor(() => expect(bodyOf("/api/sessions/2/priority")).toEqual({ to: "top" }));
  });
});
