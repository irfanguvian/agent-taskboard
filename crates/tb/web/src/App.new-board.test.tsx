import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

const { keysInTerminal } = vi.hoisted(() => ({ keysInTerminal: [] as string[] }));

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number; pane?: string }) => (
    <div className="terminal-host" data-testid="terminal">
      terminal {props.sessionId ?? props.pane}
      <textarea ref={(field) => field?.addEventListener("keydown", (event) => keysInTerminal.push(event.key))} />
    </div>
  ),
}));

const NOW = Math.floor(new Date(2026, 11, 27, 16, 30).getTime() / 1000);
const DAY = 86_400;

type Extra = Record<string, unknown>;

function session(id: number, title: string, extra: Extra = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase: "working",
    repo: "/work/repos/shop",
    prompt: title,
    queued: false,
    stopped: false,
    closed: false,
    priority: 0,
    state: "working",
    waiting: false,
    waiting_source: null,
    activity: null,
    background: [],
    job_id: null,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    copy: { focus: null, resume: "claude --resume 1" },
    last_screen: null,
    ram_mb: 210,
    eta: null,
    created_at: NOW - 600,
    started_at: NOW - 600,
    ended_at: null,
    ...extra,
  };
}

function run(id: number, title: string, extra: Extra = {}) {
  return session(id, title, { dispatch: true, project_id: 3, run_state: "working", quick: [], verdict: null, older: [], ...extra });
}

function pane(place: string, title: string, extra: Extra = {}) {
  return { pane: place, cwd: "/work/repos/shop", title, state: "working", project_id: 3, ...extra };
}

function page(id: string, title: string, extra: Extra = {}) {
  return { id, title, kind: "verdict", state: "saved", waiting: false, at: NOW - 2 * DAY, group: "shop", session_id: null, session_title: null, url: `/api/pages/${id.slice(1)}`, answer_url: null, ...extra };
}

let sessions: ReturnType<typeof session>[];
let panes: Extra[];
let pages: Extra[];
let finished: ReturnType<typeof session>[];
let agentPages: Extra[];
let askedForPages: string[];
let sent: { path: string; body: Extra }[];

function answerGet(path: string): unknown {
  switch (path) {
    case "/api/status":
      return { running: 1, queued: 0, waiting: 0, ram_free_percent: 36, max_running: null, min_free_percent: 12, sessions_ram_mb: 210, ram_estimate_mb: 500 };
    case "/api/sessions":
      return sessions;
    case "/api/herdr":
      return panes;
    case "/api/pages":
      return pages;
    case "/api/pages/of":
      return agentPages;
    case "/api/history":
      return finished;
    case "/api/groups":
      return [{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0 }];
    case "/api/projects":
      return [{ id: 3, name: "Shop", folder: "/work/repos/shop", last_used_at: NOW, prompts_this_month: 4 }];
    case "/api/firstmate":
      return { session: null, updates: [] };
    default:
      return [];
  }
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: NOW * 1000 });
  keysInTerminal.length = 0;
  sessions = [];
  panes = [];
  pages = [];
  finished = [];
  agentPages = [];
  askedForPages = [];
  sent = [];
  vi.stubGlobal(
    "EventSource",
    class {
      addEventListener() {}
      close() {}
    },
  );
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string, init?: { method?: string; body?: string }) => {
      const { pathname: path, search } = new URL(input, "http://127.0.0.1:7777");
      if (path === "/api/pages/of") askedForPages.push(search);
      const isGet = (init?.method ?? "GET") === "GET";
      const body = init?.body ? (JSON.parse(init.body) as Extra) : {};
      if (!isGet) sent.push({ path, body });
      if (path === "/api/pages/keep") pages = pages.map((entry) => (entry.id === body.id ? { ...entry, kept: body.keep, goes_at: undefined } : entry));
      return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(isGet ? answerGet(path) : { ok: true }) });
    }),
  );
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function openScreen(name: "home" | "board" | "pages" | "history") {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId(`tab-${name}`));
  return user;
}

const column = (name: string) => within(screen.getByTestId(`column-${name}`));

function expectOnlyTheTerminal(sheet: HTMLElement) {
  expect(within(sheet).getByTestId("terminal")).toBeVisible();
  const fields = within(sheet).queryAllByRole("textbox");
  expect(fields.map((field) => field.closest(".terminal-host") !== null)).toEqual([true]);
  for (const name of ["Send", "Continue", "Commit and Push", "Yes"]) {
    expect(within(sheet).queryByRole("button", { name })).toBeNull();
  }
}

const MOVED_FACTS = ["Agent", "RAM", "Started", "Branch", "Folder", "Ready"];

describe("the Overview", () => {
  it("O1, O4: a run has its result and its latest lavish page, and the board asks for the page only when the Overview is shown", async () => {
    sessions = [run(1, "Clean up", { branch: "tb/clean-up", verdict: { word: "DONE", text: "Two files are gone.", needs: "Read the list", at: NOW } })];
    agentPages = [page("la1b2c3d4e5f60718", "Clean up: result", { kind: "page", url: "/api/lavish/a1b2c3d4e5f60718", answer_url: "http://127.0.0.1:4387/session/a1b2c3d4e5f60718" })];
    const user = await openScreen("home");
    await user.click(await screen.findByTestId("run-1"));
    const sheet = within(await screen.findByTestId("run-sheet"));
    expect(askedForPages).toEqual([]);
    await user.click(sheet.getByRole("button", { name: "Overview" }));
    const links = within(await sheet.findByRole("region", { name: "Pages" }));
    expect(links.getByText("Latest Lavish Page")).toBeVisible();
    expect(links.getByRole("link", { name: "Clean up: result" })).toHaveAttribute("href", "http://127.0.0.1:4387/session/a1b2c3d4e5f60718");
    expect(askedForPages).toEqual(["?session=1"]);
    expect(sheet.getByText("Two files are gone.")).toBeVisible();
    expect(sheet.getByText("Read the list")).toBeVisible();
    for (const name of MOVED_FACTS) expect(sheet.queryByText(name)).toBeNull();
  });

  it("O1, O4: an own session asks with its window, a link outside this computer opens the copy, and no page means no list", async () => {
    panes = [pane("w9:p1", "Fix the login", { state: "blocked", question: "Which color?", started_at: NOW - 600, ram_mb: 210 })];
    agentPages = [page("la1b2c3d4e5f60718", "Login plan", { kind: "page", url: "/api/lavish/a1b2c3d4e5f60718", answer_url: "http://elsewhere.example/session" })];
    const user = await openScreen("home");
    await user.click(await screen.findByRole("button", { name: "Open Fix the login" }));
    const sheet = within(await screen.findByTestId("pane-sheet"));
    await user.click(sheet.getByRole("button", { name: "Overview" }));
    expect(await sheet.findByRole("link", { name: "Login plan" })).toHaveAttribute("href", "/api/lavish/a1b2c3d4e5f60718");
    expect(askedForPages).toEqual(["?pane=w9%3Ap1"]);
    for (const name of MOVED_FACTS) expect(sheet.queryByText(name)).toBeNull();
    agentPages = [];
    await user.click(sheet.getByRole("button", { name: "Terminal" }));
    await user.click(sheet.getByRole("button", { name: "Overview" }));
    await waitFor(() => expect(askedForPages).toHaveLength(2));
    await waitFor(() => expect(sheet.queryByRole("region", { name: "Pages" })).toBeNull());
  });

  it("O4: a page that comes while the Overview is open shows up by itself", async () => {
    sessions = [run(1, "Clean up")];
    const user = await openScreen("home");
    await user.click(await screen.findByTestId("run-1"));
    const sheet = within(await screen.findByTestId("run-sheet"));
    vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"], now: NOW * 1000 });
    await user.click(sheet.getByRole("button", { name: "Overview" }));
    expect(askedForPages).toEqual(["?session=1"]);
    agentPages = [page("la1b2c3d4e5f60718", "Clean up: result", { kind: "page" })];
    act(() => void vi.advanceTimersByTime(15_000));
    expect(await sheet.findByRole("link", { name: "Clean up: result" })).toBeVisible();
  });

  it("O1, O2, O4: a ticket has its verdict and plan in the Overview, and its agent, RAM, start and ready time in Details", async () => {
    sessions = [session(2, "Export page", { eta: { at: NOW + 1800, guess: false } })];
    agentPages = [page("p7", "Export: result"), page("p5", "Export: plan", { kind: "plan" })];
    const user = await openScreen("board");
    await user.click(within(await screen.findByTestId("card-2")).getByText("Export page"));
    const sheet = within(await screen.findByTestId("detail"));
    expect(askedForPages).toEqual([]);
    await user.click(sheet.getByRole("tab", { name: "Overview" }));
    const overview = within(sheet.getByRole("tabpanel", { name: "Overview" }));
    const links = within(await overview.findByRole("region", { name: "Pages" }));
    expect(askedForPages).toEqual(["?session=2"]);
    expect(links.getAllByRole("listitem").map((line) => line.textContent)).toEqual([
      expect.stringMatching(/^VerdictExport: result/),
      expect.stringMatching(/^PlanExport: plan/),
    ]);
    expect(links.getByRole("link", { name: "Export: result" })).toHaveAttribute("href", "/api/pages/7");
    expect(overview.getByRole("region", { name: "What Happened" })).toBeVisible();
    for (const name of MOVED_FACTS) expect(overview.queryByText(name)).toBeNull();
    await user.click(sheet.getByRole("tab", { name: "Details" }));
    const details = within(sheet.getByRole("tabpanel", { name: "Details" }));
    for (const text of ["tb-2", "210 MB", "Started", "Ready", "~17:00", "Branch"]) expect(details.getByText(text)).toBeVisible();
  });
});

describe("the first screen", () => {
  it("H1: the lists come first, and the line to start an agent is below them", async () => {
    sessions = [run(1, "Clean up")];
    await openScreen("home");
    const row = await screen.findByTestId("run-1");
    const line = screen.getByLabelText("What should an agent do?");
    expect(row.compareDocumentPosition(line)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  });
});

describe("the popup", () => {
  it("T1: a run that asks and an own session have only the terminal below the head", async () => {
    sessions = [run(1, "Clean up", { run_state: "needs_you", question: "Hide it?", quick: ["Yes"], step: "planning" })];
    panes = [pane("w9:p1", "Fix the login", { state: "blocked", question: "Which color?", quick: ["Yes"], step: "planning" })];
    const user = await openScreen("home");
    await user.click(await screen.findByRole("button", { name: "Open Clean up" }));
    const sheet = await screen.findByTestId("run-sheet");
    expectOnlyTheTerminal(sheet);
    await user.click(within(sheet).getByRole("button", { name: "Close" }));
    await user.click(screen.getByRole("button", { name: "Open Fix the login" }));
    expectOnlyTheTerminal(await screen.findByTestId("pane-sheet"));
  });

  it("T1: the terminal of a ticket has nothing below it, and its parts stay one click away", async () => {
    sessions = [
      session(1, "Export", { orchestrator: true, workers: [{ id: 2, title: "Export page", phase: "working", state: "working", stopped: false, waiting: false }] }),
      session(2, "Export page", { parent: { id: 1, title: "Export" } }),
    ];
    const user = await openScreen("board");
    await user.click(within(await screen.findByTestId("card-1")).getByText("Export"));
    const sheet = await screen.findByTestId("detail");
    expectOnlyTheTerminal(sheet);
    await user.click(within(sheet).getByTestId("worker-2"));
    await waitFor(() => expect(within(sheet).getByRole("heading", { name: "Export page" })).toBeInTheDocument());
    expect(within(sheet).getByTestId("terminal")).toHaveTextContent("terminal 2");
  });

  it("T2: Esc closes until he types or clicks in the terminal, then it goes to Claude; Shift Esc always closes", async () => {
    sessions = [run(1, "Clean up", { step: "working" })];
    const user = await openScreen("home");
    const open = async () => {
      await user.click(await screen.findByTestId("run-1"));
      return within(await screen.findByTestId("run-sheet")).getByRole<HTMLTextAreaElement>("textbox");
    };
    const isOpen = () => screen.queryByTestId("run-sheet") !== null;

    (await open()).focus();
    await user.keyboard("{Escape}");
    expect(isOpen()).toBe(false);
    expect(keysInTerminal).toEqual([]);

    (await open()).focus();
    await user.keyboard("y{Escape}");
    expect(isOpen()).toBe(true);
    expect(keysInTerminal).toEqual(["y", "Escape"]);
    await user.keyboard("{Shift>}{Escape}{/Shift}");
    expect(isOpen()).toBe(false);
    expect(keysInTerminal.filter((key) => key === "Escape")).toHaveLength(1);

    for (const use of [fireEvent.mouseDown, fireEvent.paste]) {
      use(await open());
      (await screen.findByTestId("run-sheet")).querySelector("textarea")!.focus();
      await user.keyboard("{Escape}");
      expect(isOpen()).toBe(true);
      await user.keyboard("{Shift>}{Escape}{/Shift}");
      expect(isOpen()).toBe(false);
    }
  });
});

describe("a button that goes away", () => {
  it("T3: Start Again is in the head, and Esc still closes the popup after that button is gone", async () => {
    sessions = [run(1, "Clean up", { run_state: "not_started", error: "herdr did not answer", step: "backlog" })];
    const user = await openScreen("home");
    await user.click(await screen.findByRole("button", { name: "Open Clean up" }));
    const sheet = within(await screen.findByTestId("run-sheet"));
    sessions = [run(1, "Clean up", { step: "working" })];
    await user.click(sheet.getByRole("button", { name: "Start Again" }));
    expect(sent.at(-1)?.path).toBe("/api/sessions/1/retry");
    await waitFor(() => expect(sheet.queryByRole("button", { name: "Start Again" })).toBeNull());
    await user.keyboard("{Escape}");
    expect(screen.queryByTestId("run-sheet")).toBeNull();
  });
});

describe("the board", () => {
  it("T5: each agent is on the board one time, in the column of its step, and opens from there", async () => {
    sessions = [
      run(1, "Plan the mail", { run_state: "needs_you", question: "Which one?", step: "planning" }),
      run(2, "Read the diff", { step: "reviewing" }),
      run(3, "Sort the photos", { run_state: "ready", verdict: { word: null, text: "All sorted.", needs: null, at: NOW }, step: "final" }),
      run(4, "Clean the disk", { run_state: "paused", step: "backlog" }),
      session(5, "Move the login", { phase: "reviewing", step: null, waiting: true, waiting_source: "page" }),
      session(6, "Ship the docs", { phase: "final", step: null, state: "idle" }),
    ];
    panes = [
      pane("w9:p1", "Fix the search", { step: "working" }),
      pane("w9:p2", "Tidy the docs", { question: "Which folder?" }),
      pane("w9:p3", "Just opened", { state: "idle", step: null }),
    ];
    const user = await openScreen("board");
    expect(await column("planning").findByTestId("card-1")).toHaveTextContent("Plan the mail");
    expect(column("reviewing").getByTestId("card-2")).toHaveTextContent("Read the diff");
    expect(column("reviewing").getByTestId("card-5")).toHaveTextContent("Move the login");
    expect(column("reviewing").getByTestId("card-5")).toHaveTextContent("Waits for plan page");
    expect(column("reviewing").getByTestId("card-5")).not.toHaveTextContent(/waiting/i);
    expect(column("final").getByTestId("card-6")).toHaveTextContent("Finished, ready to read");
    expect(column("final").getByTestId("card-3")).toHaveTextContent("Sort the photos");
    expect(column("backlog").getByTestId("card-4")).toHaveTextContent("Clean the disk");
    expect(column("working").getByTestId("card-w9:p1")).toHaveTextContent("Fix the search");
    expect(column("working").getByTestId("card-w9:p2")).toHaveTextContent("Tidy the docs");
    expect(within(screen.getByTestId("board")).getAllByTestId(/^card-/)).toHaveLength(8);
    expect(screen.queryByText("Just opened")).toBeNull();
    expect(document.title).toBe("(3) agent-taskboard");

    await user.click(column("working").getByTestId("card-w9:p1"));
    await user.click(within(await screen.findByTestId("pane-sheet")).getByRole("button", { name: "Close" }));
    await user.click(column("planning").getByTestId("card-1"));
    expect(await screen.findByRole("dialog", { name: "Plan the mail" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await user.click(screen.getByTestId("tab-home"));
    expect(within(await screen.findByRole("region", { name: "Running" })).getByTestId("pane-w9:p3")).toHaveTextContent("Just opened");
  });
});

describe("groups", () => {
  it("G1: the head of the board has only New, and a card still names its project", async () => {
    sessions = [session(1, "Export")];
    await openScreen("board");
    expect(await screen.findByTestId("card-1")).toHaveTextContent("shop");
    const buttons = within(screen.getByTestId("toolbar")).getAllByRole("button");
    expect(buttons.map((button) => button.textContent)).toEqual(["New"]);
  });
});

describe("7 days", () => {
  it("T6: a page says when only its text stays, Keep stops that, and a text page says so", async () => {
    pages = [
      page("p12", "Login verdict", { goes_at: Math.floor(new Date(2026, 11, 30, 12).getTime() / 1000) }),
      page("p11", "Old plan", { kind: "plan", state: "text", at: NOW - 9 * DAY }),
    ];
    const user = await openScreen("pages");
    expect(await screen.findByTestId("page-p11")).toHaveTextContent("text only");
    expect(screen.getByTestId("page-p12")).not.toHaveTextContent("text only");
    expect(screen.getByRole("heading", { name: "Login verdict" }).closest("header")).toHaveTextContent("text only from 30 Dec");

    await user.click(screen.getByRole("button", { name: "Keep" }));
    expect(sent).toEqual([{ path: "/api/pages/keep", body: { id: "p12", keep: true } }]);
    const kept = await screen.findByRole("button", { name: "Kept" });
    expect(kept).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByText(/text only from/)).toBeNull();
    await user.click(kept);
    expect(sent.at(-1)).toEqual({ path: "/api/pages/keep", body: { id: "p12", keep: false } });

    await user.click(screen.getByTestId("page-p11"));
    expect(screen.queryByRole("button", { name: /^Kee?pt?$/ })).toBeNull();
    expect(screen.getByTitle("Preview")).toHaveAttribute("src", "/api/pages/11");
  });

  it("T7: History has the last 7 days first, and older ones can still be resumed", async () => {
    finished = [
      session(4, "New one", { phase: "done", closed: true, ended_at: NOW - 6 * DAY }),
      session(7, "Old one", { phase: "done", closed: true, ended_at: NOW - 8 * DAY }),
    ];
    const user = await openScreen("history");
    const recent = await screen.findByRole("region", { name: "Last 7 Days" });
    const older = screen.getByRole("region", { name: "Older, Context Only" });
    expect(within(recent).getAllByTestId(/^history-/).map((row) => row.dataset.testid)).toEqual(["history-4"]);
    expect(within(older).getAllByTestId(/^history-/).map((row) => row.dataset.testid)).toEqual(["history-7"]);
    await user.click(within(older).getByText("Old one"));
    const popup = within(await screen.findByTestId("detail"));
    expect(popup.getByRole("tab", { name: "Overview" })).toHaveAttribute("aria-selected", "true");
    await user.click(popup.getByRole("button", { name: "Close" }));
    await user.click(within(older).getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(sent).toEqual([{ path: "/api/sessions/7/reopen", body: {} }]));
  });
});
