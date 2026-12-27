import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number; pane?: string }) => <div data-testid="terminal">terminal {props.sessionId ?? props.pane}</div>,
}));

const BASE = "http://127.0.0.1:7777";
const NOW = Math.floor(Date.now() / 1000);
const DAY = 86_400;
const SHOP = 3;
const API = 5;
const DOCS = 7;

const PROJECTS = [
  { id: SHOP, name: "Shop", folder: "/work/repos/shop", last_used_at: NOW - 60, prompts_this_month: 40, rules: "1 skill, 16 KB" },
  { id: API, name: "Api", folder: "/work/repos/api", last_used_at: NOW - 3600, prompts_this_month: 12, rules: null },
  { id: DOCS, name: "Docs", folder: "/work/docs", last_used_at: NOW - DAY, prompts_this_month: 3, rules: null },
];

const MODELS = [
  { id: "claude-opus-5-6", name: "Opus 5.6" },
  { id: "claude-sonnet-5-6", name: "Sonnet 5.6" },
];

type Extra = Record<string, unknown>;

function ownSession(extra: Extra = {}) {
  return { pane: "w9:p1", cwd: "/work/repos/shop", title: "Fix the login", state: "idle", project_id: SHOP, ...extra };
}

function run(id: number, title: string, extra: Extra = {}) {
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
    scope: null,
    goal: null,
    done_check: null,
    branch: null,
    worktree: "/work/repos/shop",
    workspace_id: `w${id}`,
    pane_id: `p${id}`,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    copy: { focus: `herdr agent focus tb-${id}`, resume: null },
    last_screen: null,
    ram_mb: 210,
    ram_peak_mb: 210,
    ram_estimate_mb: null,
    eta: null,
    created_at: NOW - 600,
    started_at: NOW - 600,
    ended_at: null,
    dispatch: true,
    project_id: SHOP,
    button_id: null,
    by_itself: false,
    held: false,
    run_state: "working",
    question: null,
    quick: [],
    verdict: null,
    code: false,
    asleep: false,
    older: [],
    ...extra,
  };
}

type Run = ReturnType<typeof run>;
type Answer = { status?: number; body: unknown };

let sessions: Run[];
let panes: Extra[];
let buttons: Extra[];
let reminders: Extra[];
let guesses: { text: string; signal: AbortSignal | undefined }[];
let answerGuess: (text: string) => Promise<Answer>;
let answerGo: (body: Extra) => Answer;
let sent: { method: string; path: string; body: Extra }[];
let asked: string[];
let freeRam: number;
let heldBack: Promise<void> | null;
let chosen: Extra;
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
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

const sure = (projectId: number): Answer => ({ body: { state: "sure", project_id: projectId, three: [SHOP, API, DOCS], risky: false, votes: 2 } });
const unsure = (three: number[], risky = false): Answer => ({ body: { state: "unsure", project_id: null, three, risky, votes: 2 } });

function startHeldRun(body: Extra): Answer {
  const id = 100 + sessions.length;
  const held = run(id, String(body.text), { held: true, run_state: "starting", project_id: body.project_id, started_at: null });
  sessions.push(held);
  return { status: 201, body: { session: held, others: [SHOP, API, DOCS].filter((other) => other !== body.project_id).slice(0, 2) } };
}

function handlePost(method: string, path: string, body: Extra): Answer {
  sent.push({ method, path, body });
  if (path === "/api/go") return answerGo(body);
  const move = /^\/api\/sessions\/(\d+)\/move$/.exec(path);
  if (move) {
    const old = sessions.find((session) => session.id === Number(move[1]))!;
    sessions = sessions.filter((session) => session !== old);
    return startHeldRun({ text: old.prompt, project_id: body.project_id });
  }
  const takenBack = /^\/api\/sessions\/(\d+)\/take-back$/.exec(path);
  if (takenBack) {
    const old = sessions.find((session) => session.id === Number(takenBack[1]))!;
    sessions = sessions.filter((session) => session !== old);
    return { body: { text: old.prompt, kept: body.keep } };
  }
  if (/^\/api\/buttons\/\d+\/press$/.test(path)) {
    const working = sessions.find((session) => session.button_id === Number(path.split("/")[3]));
    return working ? { body: { session: working, already_running: true } } : { status: 201, body: { session: run(90, "Digest", { button_id: 1 }), already_running: false } };
  }
  if (path === "/api/settings") {
    chosen = body;
    return handleGet(path);
  }
  return { body: { ok: true } };
}

function handleGet(path: string): Answer {
  switch (path) {
    case "/api/settings":
      return { body: { ...chosen, models: MODELS, efforts: ["low", "medium", "high", "xhigh", "max"] } };
    case "/api/status":
      return {
        body: { running: 1, queued: 0, waiting: 0, ram_free_percent: freeRam, max_running: null, min_free_percent: 12, sessions_ram_mb: 210, ram_estimate_mb: 500, room_for_runs: 4, needs_you: 0, ram_apps: [] },
      };
    case "/api/sessions":
      return { body: sessions };
    case "/api/projects":
      return { body: PROJECTS };
    case "/api/buttons":
      return { body: buttons };
    case "/api/herdr":
      return { body: panes };
    case "/api/reminders":
      return { body: reminders };
    case "/api/firstmate":
      return { body: { session: null, updates: [] } };
    case "/api/audit":
      return { body: { model: "Opus 5.6", is_new_model: false, places: [] } };
    default:
      return path.startsWith("/api/sessions/") ? { body: sessions.find((session) => path === `/api/sessions/${session.id}`) ?? { error: "not found" } } : { body: [] };
  }
}

beforeEach(() => {
  window.location.hash = "";
  sources = [];
  guesses = [];
  sent = [];
  asked = [];
  freeRam = 36;
  heldBack = null;
  chosen = { model: "claude-opus-5-6", effort: "high" };
  sessions = [];
  panes = [];
  buttons = [];
  reminders = [];
  answerGuess = () => Promise.resolve(sure(SHOP));
  answerGo = startHeldRun;
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string, init?: { method?: string; body?: string; signal?: AbortSignal }) => {
      const path = new URL(input, BASE).pathname;
      const method = init?.method ?? "GET";
      const body = init?.body ? (JSON.parse(init.body) as Extra) : {};
      if (path === "/api/guess") {
        guesses.push({ text: String(body.text), signal: init?.signal });
        return answerGuess(String(body.text)).then((answer) => reply(answer.body, answer.status));
      }
      if (method === "GET") asked.push(path);
      const answer = method === "GET" ? handleGet(path) : handlePost(method, path, body);
      if (path === "/api/status" && heldBack !== null) return heldBack.then(() => reply(answer.body, answer.status));
      return reply(answer.body, answer.status);
    }),
  );
});

afterEach(() => vi.unstubAllGlobals());

async function emit(topic: string) {
  await act(async () => {
    for (const source of sources) for (const listener of source.listeners.changed ?? []) listener({ data: topic });
  });
}

const bodiesOf = (path: string) => sent.filter((request) => request.path === path).map((request) => request.body);
const box = () => screen.getByLabelText<HTMLTextAreaElement>("What should an agent do?");
const project = () => screen.getByLabelText<HTMLSelectElement>("Project");
const region = (name: string) => screen.findByRole("region", { name });

async function openHome() {
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole("option", { name: "Docs" });
  return user;
}

async function sendWords(user: ReturnType<typeof userEvent.setup>, words: string) {
  await user.type(box(), words);
  await screen.findByText("Both votes agree", undefined, { timeout: 3000 });
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  return screen.findByTestId("launch");
}

describe("the first screen", () => {
  it("H1: opens on Home with the left side, without Ask bubble, Reminders tab and group chips", async () => {
    await openHome();
    expect(screen.getByRole("heading", { name: "Agents" })).toBeInTheDocument();
    const views = screen.getByRole("tablist", { name: "View" });
    for (const name of ["Agents", "Board", "Pages", "History", "Prompt Audit"]) {
      expect(await within(views).findByRole("tab", { name: new RegExp(`^${name}`) })).toBeInTheDocument();
    }
    expect(screen.getByTestId("tab-home")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId(`project-${SHOP}`)).toHaveTextContent("Shop");
    expect(screen.getByTestId("tab-projects")).toHaveTextContent("All 3 Projects");
    expect(screen.queryByRole("button", { name: "Ask about sessions" })).toBeNull();
    expect(screen.queryByTestId("tab-reminders")).toBeNull();
    expect(screen.queryByTestId("group-all")).toBeNull();
  });

  it("H16: a run is on the first screen and one time on the Board, in the column of its step", async () => {
    sessions = [run(1, "Fix the search", { step: "reviewing" })];
    const user = await openHome();
    expect(within(await region("Running")).getByTestId("run-1")).toHaveTextContent("Fix the search");
    await user.click(screen.getByTestId("tab-board"));
    expect(await within(await screen.findByTestId("column-reviewing")).findByText("Fix the search")).toBeInTheDocument();
    expect(screen.getAllByText("Fix the search")).toHaveLength(1);
  });
});

describe("the send box", () => {
  it("H2: a clear prompt starts with one press, the box is free and the strip says it is not sent yet", async () => {
    const user = await openHome();
    const strip = await sendWords(user, "fix the search");
    expect(bodiesOf("/api/go")).toEqual([expect.objectContaining({ text: "fix the search", project_id: SHOP })]);
    expect(box()).toHaveValue("");
    expect(strip).toHaveTextContent("Starts in Shop");
    expect(strip).toHaveTextContent("not sent yet");
  });

  it("H3: an unclear prompt shows three buttons and key 1 sends it to the first", async () => {
    answerGuess = () => Promise.resolve(unsure([API, SHOP, DOCS]));
    const user = await openHome();
    await user.type(box(), "run the app");
    const choices = await screen.findByRole("group", { name: "Likely projects" }, { timeout: 3000 });
    expect(within(choices).getAllByRole("button").map((button) => button.textContent)).toEqual(["Api1", "Shop2", "Docs3"]);
    expect(screen.getByText("Where should this run?")).toBeInTheDocument();
    expect(box()).toHaveFocus();
    expect(sent).toEqual([]);
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(within(choices).getAllByRole("button")[0]).toHaveFocus();
    expect(sent).toEqual([]);
    await user.keyboard("1");
    await screen.findByTestId("launch");
    expect(bodiesOf("/api/go")).toEqual([expect.objectContaining({ text: "run the app", project_id: API })]);
  });

  it("H4: a risky prompt asks where, also when it is clear", async () => {
    answerGuess = () => Promise.resolve(unsure([SHOP, API, DOCS], true));
    const user = await openHome();
    await user.type(box(), "deploy the shop");
    expect(await screen.findByText("This can touch something live. Where?", undefined, { timeout: 3000 })).toBeInTheDocument();
  });

  it("H5: Option 1 in the strip moves the run to the first other project", async () => {
    const user = await openHome();
    await sendWords(user, "fix the search");
    await user.keyboard("{Alt>}[Digit1]{/Alt}");
    await waitFor(() => expect(screen.getByTestId("launch")).toHaveTextContent("Starts in Api"));
    expect(bodiesOf("/api/sessions/100/move")).toEqual([{ project_id: API }]);
    expect(box()).toHaveValue("");
  });

  it("H6: Esc stops the start and gives the words back", async () => {
    const user = await openHome();
    await sendWords(user, "fix the search");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(box()).toHaveValue("fix the search"));
    expect(bodiesOf("/api/sessions/100/take-back")).toEqual([{ keep: false }]);
    expect(screen.queryByTestId("launch")).toBeNull();
  });

  it("H6: Stop while the next words are typed keeps both: the old words go to History", async () => {
    const user = await openHome();
    const strip = await sendWords(user, "fix the search");
    await user.type(box(), "and then");
    await user.click(within(strip).getByRole("button", { name: /^Stop/ }));
    await waitFor(() => expect(bodiesOf("/api/sessions/100/take-back")).toEqual([{ keep: true }]));
    expect(box()).toHaveValue("and then");
    expect(await screen.findByText("Stopped. Your words are in History")).toBeInTheDocument();
  });

  it("H7: low RAM names the app to close, keeps the words, and Start Anyway starts it", async () => {
    answerGo = (body) =>
      body.force === true
        ? startHeldRun(body)
        : { status: 409, body: { error: "RAM is low: 9% free.", low_ram: { free: 9, apps: [{ name: "Painter", mb: 980 }], asleep: 2 } } };
    const user = await openHome();
    await user.type(box(), "fix the search");
    await screen.findByText("Both votes agree", undefined, { timeout: 3000 });
    await user.click(screen.getByRole("button", { name: "Run" }));
    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("9% free");
    expect(notice).toHaveTextContent("Painter");
    expect(box()).toHaveValue("fix the search");
    await user.click(within(notice).getByRole("button", { name: "Start Anyway" }));
    await screen.findByTestId("launch");
    expect(bodiesOf("/api/go").map((body) => body.force === true)).toEqual([false, true]);
    expect(box()).toHaveValue("");
  });

  it("H8: when the words are sent the strip goes and the next words stay", async () => {
    const user = await openHome();
    await sendWords(user, "fix the search");
    await user.type(box(), "next one");
    sessions = sessions.map((session) => ({ ...session, held: false, run_state: "working" }));
    await emit("sessions");
    await waitFor(() => expect(screen.queryByTestId("launch")).toBeNull());
    expect(box()).toHaveValue("next one");
    expect(within(await region("Running")).getByTestId("run-100")).toHaveTextContent("fix the search");
  });

  it("H9: an answer for older words is ignored", async () => {
    const releases: ((answer: Answer) => void)[] = [];
    answerGuess = () => new Promise((resolve) => releases.push(resolve));
    const user = await openHome();
    await user.type(box(), "fix the search");
    await waitFor(() => expect(releases).toHaveLength(1), { timeout: 3000 });
    await user.type(box(), " in the api");
    await waitFor(() => expect(releases).toHaveLength(2), { timeout: 3000 });
    expect(guesses[0].signal?.aborted).toBe(true);
    await act(async () => releases[1](sure(API)));
    await waitFor(() => expect(project()).toHaveValue(String(API)));
    await act(async () => releases[0](sure(DOCS)));
    expect(project()).toHaveValue(String(API));
  });

  it("H17: Run before the project is known starts as soon as the answer is there", async () => {
    let release: (answer: Answer) => void = () => {};
    answerGuess = () => new Promise((resolve) => (release = resolve));
    const user = await openHome();
    await user.type(box(), "fix the search");
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(await screen.findByText("Finding the project…")).toBeInTheDocument();
    await waitFor(() => expect(guesses.at(-1)?.text).toBe("fix the search"));
    expect(sent).toEqual([]);
    await act(async () => release(sure(DOCS)));
    await screen.findByTestId("launch");
    expect(bodiesOf("/api/go")).toEqual([expect.objectContaining({ text: "fix the search", project_id: DOCS })]);
  });

  it("H20: the cursor is in the box when the board opens and when he comes back to it", async () => {
    const user = await openHome();
    const comeBack = () => act(async () => void window.dispatchEvent(new Event("focus")));
    expect(box()).toHaveFocus();
    screen.getByRole("button", { name: "New Button" }).focus();
    await comeBack();
    expect(box()).toHaveFocus();
    project().focus();
    await comeBack();
    expect(project()).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "New Button" }));
    const close = within(await screen.findByRole("dialog", { name: "New Button" })).getByRole("button", { name: "Cancel" });
    close.focus();
    await comeBack();
    expect(close).toHaveFocus();
  });

  it("H13: Run Here picks the project, puts the cursor in the box and asks nobody", async () => {
    const user = await openHome();
    await user.click(screen.getByTestId("tab-projects"));
    const row = (await screen.findByRole("cell", { name: "Docs" })).closest("tr")!;
    await user.click(within(row).getByRole("button", { name: "Run Here" }));
    expect(box()).toHaveFocus();
    expect(project()).toHaveValue(String(DOCS));
    await user.keyboard("write the intro{Meta>}{Enter}{/Meta}");
    await screen.findByTestId("launch");
    expect(guesses).toEqual([]);
    expect(bodiesOf("/api/go")).toEqual([expect.objectContaining({ text: "write the intro", project_id: DOCS })]);
  });
});

describe("buttons, answers and results", () => {
  const digest = { id: 1, name: "Digest", icon: "case", kind: "run", project_id: SHOP, prompt: "/digest", last_run_at: null, next_run_at: null, running_session_id: null };

  it("H10: a press starts the button, and a press on a working one opens its run", async () => {
    buttons = [digest];
    const user = await openHome();
    const card = await screen.findByTestId("button-1");
    expect(card).toHaveTextContent("Not used yet");
    await user.click(within(card).getByRole("button", { name: /^Digest/ }));
    await waitFor(() => expect(bodiesOf("/api/buttons/1/press")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
    sessions = [run(90, "Digest", { button_id: 1 })];
    await emit("sessions");
    await user.click(within(screen.getByTestId("button-1")).getByRole("button", { name: /^Digest/ }));
    expect(await screen.findByRole("dialog", { name: "Digest" })).toBeInTheDocument();
  });

  it("H18: a new button is saved with its project and prompt", async () => {
    const user = await openHome();
    await user.click(screen.getByRole("button", { name: "New Button" }));
    const sheet = await screen.findByRole("dialog", { name: "New Button" });
    await user.type(within(sheet).getByLabelText("Name"), "Digest");
    await user.selectOptions(within(sheet).getByLabelText("Runs in"), String(API));
    await user.type(within(sheet).getByLabelText("Prompt"), "sort the inbox");
    await user.click(within(sheet).getByRole("button", { name: "Save Button" }));
    await waitFor(() => expect(bodiesOf("/api/buttons")).toEqual([expect.objectContaining({ name: "Digest", project_id: API, prompt: "sort the inbox" })]));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("H14: a question is answered on Home, with the quick answer or with his words", async () => {
    sessions = [run(1, "Clean up", { run_state: "needs_you", question: "May I hide one more folder?", quick: ["Yes"], waiting: true, waiting_source: "ask" })];
    const user = await openHome();
    const row = await within(await region("Needs You")).findByTestId("run-1");
    expect(row).toHaveTextContent("May I hide one more folder?");
    await user.click(within(row).getByRole("button", { name: "Yes" }));
    await user.type(within(row).getByRole("textbox"), "only that one{Enter}");
    await waitFor(() => expect(bodiesOf("/api/sessions/1/send")).toEqual([{ text: "Yes" }, { text: "only that one" }]));
    expect(screen.getByTestId("tab-home")).toHaveTextContent("1");
  });

  it("H14: a run that did not start says why and can start again", async () => {
    sessions = [run(1, "Clean up", { run_state: "not_started", question: "It did not start: herdr is not running", started_at: null })];
    const user = await openHome();
    const row = await within(await region("Needs You")).findByTestId("run-1");
    expect(row).toHaveTextContent("herdr is not running");
    await user.click(within(row).getByRole("button", { name: "Start Again" }));
    await waitFor(() => expect(bodiesOf("/api/sessions/1/retry")).toHaveLength(1));
  });

  it("H32: before the first words are out the sheet takes no message, a failed start can start again", async () => {
    sessions = [
      run(1, "Clean up", { run_state: "starting", started_at: null }),
      run(2, "Tidy", { run_state: "not_started", question: "It did not start: herdr is not running", started_at: null }),
    ];
    const user = await openHome();
    await user.click(await within(await region("Running")).findByTestId("run-1"));
    const starting = await screen.findByTestId("run-sheet");
    for (const name of ["Continue", "Commit and Push", "Send", "Start Again"]) expect(within(starting).queryByRole("button", { name })).toBeNull();
    expect(within(starting).queryByLabelText("Message")).toBeNull();
    await user.click(within(starting).getByRole("button", { name: "Close" }));
    await user.click(within(await region("Needs You")).getByRole("button", { name: "Open Tidy" }));
    const failed = await screen.findByTestId("run-sheet");
    expect(within(failed).getByText("It did not start: herdr is not running")).toBeVisible();
    expect(within(failed).queryByLabelText("Message")).toBeNull();
    await user.click(within(failed).getByRole("button", { name: "Start Again" }));
    await waitFor(() => expect(bodiesOf("/api/sessions/2/retry")).toHaveLength(1));
  });

  it("H32: the live terminal of a starting run connects by itself once it has started", async () => {
    sessions = [run(1, "Clean up", { run_state: "starting", started_at: null, agent_name: "tb-1", pane_id: "p1" })];
    const user = await openHome();
    await user.click(await within(await region("Running")).findByTestId("run-1"));
    const sheet = await screen.findByTestId("run-sheet");
    expect(sheet).toHaveTextContent("The live terminal shows here once the session starts.");
    expect(within(sheet).queryByTestId("terminal")).toBeNull();
    sessions = [run(1, "Clean up", { run_state: "working", agent_name: "tb-1", pane_id: "p1" })];
    await emit("sessions");
    expect(await within(sheet).findByTestId("terminal")).toHaveTextContent("terminal 1");
  });

  it("H15: a finished run shows its verdict, older results, Commit and Push and Done", async () => {
    sessions = [
      run(1, "Badge fix", { run_state: "ready", state: "idle", code: true, verdict: { word: "PASS", text: "42 tests pass.", needs: "Say commit and push.", at: NOW - 60 } }),
      run(2, "Digest", { run_state: "ready", state: "idle", button_id: 1, verdict: { word: "FAIL", text: "The site is down.", needs: null, at: NOW - 30 }, older: [{ id: 1, at: NOW - DAY, word: "DONE", text: "6 new ones" }] }),
    ];
    const user = await openHome();
    const ready = await region("Ready to Read");
    const badge = within(ready).getByTestId("run-1");
    expect(badge).toHaveTextContent("PASS");
    expect(badge).toHaveTextContent("42 tests pass.");
    const other = within(ready).getByTestId("run-2");
    expect(other).toHaveTextContent("FAIL");
    expect(other).toHaveTextContent("1 older result");
    expect(within(other).queryByRole("button", { name: "Commit and Push" })).toBeNull();
    await user.click(within(badge).getByRole("button", { name: "Commit and Push" }));
    await waitFor(() => expect(bodiesOf("/api/sessions/1/send")).toEqual([{ text: "Commit and push it" }]));
    await user.click(within(other).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(bodiesOf("/api/sessions/2/done")).toHaveLength(1));
  });

  it("H11: a reminder that is due or has no date is on Home with Clear, a later one is not", async () => {
    const later = new Date((NOW + 5 * DAY) * 1000).toISOString().slice(0, 10);
    reminders = [
      { id: 1, text: "Push the branch", due: "2020-01-02", session_id: null, session_title: null, created_at: NOW },
      { id: 2, text: "Ask the team", due: null, session_id: null, session_title: null, created_at: NOW },
      { id: 3, text: "Renew the domain", due: later, session_id: null, session_title: null, created_at: NOW },
    ];
    const user = await openHome();
    const list = await region("Reminders");
    expect(list).toHaveTextContent("Push the branch");
    expect(list).toHaveTextContent("Ask the team");
    expect(list).not.toHaveTextContent("Renew the domain");
    await user.click(within(within(list).getByTestId("reminder-1")).getByRole("button", { name: "Clear" }));
    await waitFor(() => expect(bodiesOf("/api/reminders/1/clear")).toHaveLength(1));
  });

  it("H12: his own herdr session is in Running and can only be opened, steered and found in herdr", async () => {
    panes = [{ pane: "w9:p1", cwd: "/work/repos/api", title: "Loose check", state: "idle", project_id: API }];
    const user = await openHome();
    await user.click(within(await region("Running")).getByTestId("pane-w9:p1"));
    const sheet = await screen.findByRole("dialog", { name: "Loose check" });
    expect(within(sheet).getByTestId("terminal")).toHaveTextContent("terminal w9:p1");
    expect(within(sheet).queryByRole("button", { name: "Stop" })).toBeNull();
    expect(within(sheet).queryByLabelText("Move to another project")).toBeNull();
    await user.click(within(sheet).getByRole("button", { name: "Open in herdr" }));
    await waitFor(() => expect(bodiesOf("/api/herdr/focus")).toEqual([{ pane: "w9:p1" }]));
    expect(within(sheet).getByTestId("terminal")).toBeVisible();
    expect(within(sheet).queryByRole("textbox")).toBeNull();
    expect(within(sheet).queryByRole("button", { name: "Send" })).toBeNull();
  });

  it("H19: a run opens with its terminal, and can be moved, stopped and opened in herdr", async () => {
    sessions = [run(1, "Fix the search")];
    const user = await openHome();
    await user.click(within(await region("Running")).getByTestId("run-1"));
    const sheet = await screen.findByRole("dialog", { name: "Fix the search" });
    expect(within(sheet).getByTestId("terminal")).toHaveTextContent("terminal 1");
    await user.click(within(sheet).getByRole("button", { name: "Open in herdr" }));
    await waitFor(() => expect(bodiesOf("/api/sessions/1/focus")).toHaveLength(1));
    await user.selectOptions(within(sheet).getByLabelText("Move to another project"), String(API));
    await waitFor(() => expect(bodiesOf("/api/sessions/1/move")).toEqual([{ project_id: API }]));
    const moved = await screen.findByRole("dialog", { name: "Fix the search" });
    await user.click(within(moved).getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(sent.filter((request) => request.path.endsWith("/done"))).toHaveLength(1));
  });
});

describe("RAM, your own herdr sessions and the model", () => {
  it("H21: a RAM change asks only for the status and shows the new number", async () => {
    await openHome();
    expect(await screen.findByText("RAM 36% free")).toBeInTheDocument();
    asked = [];
    freeRam = 29;
    await emit("ram");
    expect(await screen.findByText("RAM 29% free")).toBeInTheDocument();
    expect(asked).toEqual(["/api/status"]);
  });

  it("H21: a slow old answer never puts an old number back", async () => {
    await openHome();
    expect(await screen.findByText("RAM 36% free")).toBeInTheDocument();
    let letGo = () => {};
    heldBack = new Promise((resolve) => (letGo = resolve));
    sessions = [run(41, "New work")];
    asked = [];
    await emit("sessions");
    await waitFor(() => expect(asked).toContain("/api/status"));
    heldBack = null;
    freeRam = 29;
    await emit("ram");
    expect(await screen.findByText("RAM 29% free")).toBeInTheDocument();
    expect(screen.queryByTestId("run-41")).toBeNull();
    letGo();
    expect(await screen.findByTestId("run-41")).toBeInTheDocument();
    expect(screen.getByText("RAM 29% free")).toBeInTheDocument();
  });

  it("H22: a question in his own session is in Needs You and is answered right there", async () => {
    panes = [ownSession({ state: "blocked", question: "Which color?", quick: ["Red", "Blue"], waiting_since: NOW - 120 })];
    const user = await openHome();
    const own = await within(await region("Needs You")).findByTestId("pane-w9:p1");
    expect(own).toHaveTextContent("Which color?");
    expect(own).toHaveTextContent("Shop · 2m");
    expect(screen.getByTestId("tab-home")).toHaveTextContent("1");
    expect(within(await region("Running")).queryByTestId("pane-w9:p1")).toBeNull();
    await user.click(within(own).getByRole("button", { name: "Blue" }));
    await user.type(within(own).getByLabelText("Answer Fix the login"), "Green{Enter}");
    expect(bodiesOf("/api/herdr/send")).toEqual([
      { pane: "w9:p1", text: "Blue" },
      { pane: "w9:p1", text: "Green" },
    ]);
    await user.click(within(own).getByRole("button", { name: "Open Fix the login" }));
    const sheet = within(await screen.findByRole("dialog"));
    expect(sheet.getByTestId("terminal")).toBeVisible();
    panes = [ownSession({ state: "working" })];
    await emit("herdr");
    await waitFor(() => expect(screen.queryByLabelText("Answer Fix the login")).toBeNull());
    expect(sheet.getByTestId("terminal")).toHaveTextContent("terminal w9:p1");
    for (const name of ["Red", "Blue", "Commit and Push"]) expect(sheet.queryByRole("button", { name })).toBeNull();
    expect(bodiesOf("/api/herdr/send")).toHaveLength(2);
  });

  it("H23: his finished session is in Ready to Read until he read it, then its last line stays in Running", async () => {
    const verdict = { word: "PASS", text: "The login works.", needs: null, at: NOW - 60 };
    panes = [ownSession({ unread: true, verdict })];
    const user = await openHome();
    const own = await within(await region("Ready to Read")).findByTestId("pane-w9:p1");
    expect(own).toHaveTextContent("PASS");
    expect(own).toHaveTextContent("The login works.");
    expect(within(await region("Running")).queryByTestId("pane-w9:p1")).toBeNull();
    await user.click(within(own).getByRole("button", { name: "Done" }));
    expect(bodiesOf("/api/herdr/done")).toEqual([{ pane: "w9:p1" }]);
    panes = [ownSession({ unread: false, verdict, ram_mb: 480, started_at: NOW - 600 })];
    await emit("herdr");
    const read = await within(await region("Running")).findByTestId("pane-w9:p1");
    expect(read).toHaveTextContent("The login works.");
    expect(read).toHaveTextContent("480 MB");
    expect(read).toHaveTextContent("10m");
    expect(within(await region("Ready to Read")).queryByTestId("pane-w9:p1")).toBeNull();
  });

  it("H24: the left side shows the model of new sessions and changes it", async () => {
    const user = await openHome();
    await user.click(await screen.findByRole("button", { name: /Opus 5\.6, high/ }));
    const sheet = await screen.findByRole("dialog");
    await user.selectOptions(within(sheet).getByLabelText("Model"), "Sonnet 5.6");
    await user.selectOptions(within(sheet).getByLabelText("Effort"), "medium");
    await user.click(within(sheet).getByRole("button", { name: "Save" }));
    expect(bodiesOf("/api/settings")).toEqual([{ model: "claude-sonnet-5-6", effort: "medium" }]);
    expect(await screen.findByRole("button", { name: /Sonnet 5\.6, medium/ })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("H25: when the board comes back, the page looks for a new version", async () => {
    const script = document.createElement("script");
    script.type = "module";
    script.setAttribute("src", "/assets/index-old.js");
    document.head.append(script);
    const comeOnline = () => act(async () => sources.forEach((source) => source.listeners.open?.forEach((listener) => listener({ data: "" }))));
    await openHome();
    await comeOnline();
    expect(asked).not.toContain("/");
    await comeOnline();
    expect(asked).toContain("/");
    script.remove();
  });
});
