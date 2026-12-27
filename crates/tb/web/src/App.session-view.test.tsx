import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

const NOON = Math.floor(new Date(2026, 11, 10, 12, 0).getTime() / 1000);
const PAST_ONE = Math.floor(new Date(2026, 11, 10, 13, 5).getTime() / 1000);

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
    waiting_source: null,
    waiting_since: null,
    state: "working",
    job_id: null,
    scope: null,
    goal: null,
    priority: 0,
    branch: `tb/${id}`,
    worktree: `/work/wt/tb/${id}`,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    background: [],
    activity: null,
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
    up_next: [],
    copy: { focus: `herdr agent focus tb-${id}`, resume: null },
    ...extra,
  };
}

let sessions: ReturnType<typeof session>[];

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function page(id: number, verdict: boolean, touched_at: number) {
  return { id, path: `/work/${id}.html`, state: "live", touched_at, verdict };
}

beforeEach(() => {
  const lead = { id: 1, title: "V2.3 tickets" };
  const worker = (id: number, title: string, waiting: boolean) => ({
    id,
    title,
    phase: "planning",
    state: "working",
    stopped: false,
    waiting,
    group_id: 1,
  });
  sessions = [
    session(1, "V2.3 tickets", "working", {
      orchestrator: true,
      waiting_source: "notify",
      state: "idle",
      workers: [worker(2, "SIB-980 Entries", false), worker(3, "SIB-983 My Child", true)],
      up_next: [{ title: "SIB-981 Timeline", why: "starts after SIB-980" }],
    }),
    session(2, "SIB-980 Entries", "planning", { parent: lead, eta: { at: NOON, guess: false } }),
    session(3, "SIB-983 My Child", "planning", {
      parent: lead,
      waiting: true,
      waiting_source: "page",
      waiting_since: NOON,
      eta: { at: PAST_ONE, guess: true },
      pages: [page(27, false, 100), page(28, false, 200)],
    }),
    session(4, "Fix login", "final", {
      waiting: true,
      waiting_source: "notify",
      pages: [page(40, true, 100)],
    }),
    session(5, "Ask me", "working", { waiting: true, waiting_source: "ask", pages: [page(50, false, 100)] }),
  ];
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string, init?: { method?: string }) => {
      const url = new URL(input, "http://127.0.0.1:7777");
      if (init?.method && init.method !== "GET") return reply({ ok: true });
      switch (url.pathname) {
        case "/api/status":
          return reply({ running: 5, queued: 0, waiting: 3, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
        case "/api/sessions":
          return reply(sessions);
        case "/api/groups":
          return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 5, queued: 0, waiting: 3 }]);
        case "/api/firstmate":
          return reply({ session: null, updates: [] });
        case "/api/sessions/1/timeline":
          return reply([
            { at: NOON, kind: "phase", detail: "final", session: { id: 2, title: "SIB-980 Entries" } },
            { at: NOON - 60, kind: "phase", detail: "working", session: null },
          ]);
        default:
          return reply([]);
      }
    }),
  );
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

async function openChild(id: number) {
  const user = userEvent.setup();
  render(<App />);
  await user.click(within(await screen.findByTestId("card-1")).getByTestId(`child-${id}`));
  return { user, detail: await screen.findByTestId("detail") };
}

describe("Needs You bar", () => {
  it("S1: one row per session that waits, one click on its newest page or its session, and no row for a resting lead", async () => {
    const user = userEvent.setup();
    render(<App />);
    const bar = await screen.findByRole("region", { name: "Needs You" });
    expect(within(bar).getAllByTestId(/^need-/).map((row) => row.dataset.testid).sort()).toEqual(["need-3", "need-4", "need-5"]);
    const plan = within(within(bar).getByTestId("need-3")).getByRole("link", { name: "Open Plan" });
    expect(plan).toHaveAttribute("href", "/api/pages/28/open");
    expect(within(within(bar).getByTestId("need-4")).getByRole("link", { name: "Open Verdict" })).toHaveAttribute("href", "/api/pages/40/open");
    const ask = within(bar).getByTestId("need-5");
    expect(within(ask).queryByRole("link")).toBeNull();
    await user.click(within(ask).getByRole("button", { name: "Open Session" }));
    expect(within(await screen.findByTestId("detail")).getByRole("heading", { name: "Ask me" })).toBeInTheDocument();
  });

  it("S1: nothing waits, no bar", async () => {
    sessions = [session(1, "V2.3 tickets", "working")];
    render(<App />);
    await screen.findByTestId("card-1");
    expect(screen.queryByRole("region", { name: "Needs You" })).toBeNull();
  });
});

describe("family card", () => {
  it("S2: a resting lead watches its tickets; each ticket shows its phase, its wait and its finish time", async () => {
    render(<App />);
    const card = await screen.findByTestId("card-1");
    expect(card).toHaveAttribute("data-waiting", "false");
    expect(card).toHaveTextContent("Watching 2 tickets");
    expect(card).toHaveTextContent("0 of 2 finished · all done ~13:05 guess");
    const calm = within(card).getByTestId("child-2");
    expect(calm).toHaveTextContent("SIB-980 Entries");
    expect(calm).toHaveTextContent("Planning");
    expect(calm).toHaveTextContent("~12:00");
    expect(calm).not.toHaveTextContent("Needs You");
    expect(within(card).getByTestId("child-3")).toHaveTextContent("Needs You");
  });
});

describe("split view", () => {
  it("S3: a ticket opens beside its family, and the next ticket is one click away", async () => {
    const { user, detail } = await openChild(3);
    expect(within(detail).getByRole("heading", { name: "SIB-983 My Child" })).toBeInTheDocument();
    expect(within(detail).getByRole("link", { name: "Open Plan" })).toHaveAttribute("href", "/api/pages/28/open");
    const rail = within(detail).getByRole("navigation", { name: "Tickets" });
    expect(within(rail).getByTestId("worker-3")).toHaveAttribute("aria-current", "true");
    expect(within(rail).getByTestId("worker-2")).not.toHaveAttribute("aria-current", "true");
    await user.click(within(rail).getByTestId("worker-2"));
    await waitFor(() =>
      expect(within(screen.getByTestId("detail")).getByRole("heading", { name: "SIB-980 Entries" })).toBeInTheDocument(),
    );
    const next = screen.getByTestId("detail");
    expect(within(next).getByTestId("worker-2")).toHaveAttribute("aria-current", "true");
    expect(within(next).queryByRole("link", { name: "Open Plan" })).toBeNull();
  });

  it("S3: it opens on Terminal, and Overview is one click away", async () => {
    const { user, detail } = await openChild(2);
    expect(within(detail).getByRole("tab", { name: "Terminal" })).toHaveAttribute("aria-selected", "true");
    expect(within(detail).getByTestId("terminal")).toBeVisible();
    await user.click(within(detail).getByRole("tab", { name: "Overview" }));
    expect(within(detail).getByTestId("terminal")).not.toBeVisible();
    await user.click(within(detail).getByRole("tab", { name: "Details" }));
    expect(within(detail).getByTestId("copy-focus")).toBeVisible();
    expect(within(detail).getByTestId("terminal")).not.toBeVisible();
  });

  it("S3: a closed session opens on its saved screen", async () => {
    sessions = [session(1, "Old", "final", { closed: true, last_screen: "Verdict: PASS" })];
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    expect(within(await screen.findByTestId("detail")).getByTestId("last-screen")).toBeVisible();
  });

  it("S4: the lead shows each ticket, what happened and what is next; Resume workers only when one is stopped", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    const detail = await screen.findByTestId("detail");
    expect(within(detail).getByTestId("ticket-2")).toHaveTextContent("~12:00");
    expect(within(detail).getByTestId("ticket-3")).toHaveTextContent("Needs You");
    await user.click(within(detail).getByRole("tab", { name: "Overview" }));
    const story = await within(detail).findByRole("region", { name: "What Happened" });
    await waitFor(() => expect(within(story).getAllByRole("listitem")).toHaveLength(2));
    const [newest, oldest] = within(story).getAllByRole("listitem");
    expect(newest).toHaveTextContent(/SIB-980 Entries.*Final/);
    expect(oldest).toHaveTextContent("Working");
    const next = within(detail).getByRole("region", { name: "Up Next" });
    expect(next).toHaveTextContent("SIB-981 Timeline");
    expect(next).toHaveTextContent("starts after SIB-980");
    expect(within(detail).queryByRole("button", { name: "Resume workers" })).toBeNull();
    unmount();

    (sessions[0].workers as { stopped: boolean }[])[0].stopped = true;
    render(<App />);
    await user.click(await screen.findByTestId("card-1"));
    expect(within(await screen.findByTestId("detail")).getByRole("button", { name: "Resume workers" })).toBeInTheDocument();
  });
});
