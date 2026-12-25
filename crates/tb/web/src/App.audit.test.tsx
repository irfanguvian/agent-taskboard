import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number }) => <div data-testid="terminal">terminal {props.sessionId}</div>,
}));

const BASE = "http://127.0.0.1:7777";
const HOME = 2;
const SHOP = 3;
const DOCS = 7;
const REPORT =
  "Verdict: BLOCKED. 3 changes wait for your yes.\n\n---\n\n## Changes\n1. **`CLAUDE.md`:3** `old model`: an old model name.\n2. <b>rules.md</b> line 9: 2 * 3 * 4 and a rule twice.\n\n```diff\n- old\n\n+ **new**\n```\nThat is all.";

type Extra = Record<string, unknown>;

const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime() / 1000;

function place(projectId: number, name: string, result: string, extra: Extra = {}) {
  return { project_id: projectId, name, is_global: projectId === HOME, rules: "2 KB", checked_at: null, result, session_id: null, ...extra };
}

function report(id: number, projectId: number, title: string, extra: Extra = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase: "working",
    repo: "/work/repos/shop",
    prompt: "/doctor prompt-audit",
    queued: false,
    stopped: false,
    closed: false,
    priority: 0,
    state: "idle",
    waiting: false,
    waiting_source: null,
    activity: null,
    background: [],
    job_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    copy: { focus: null, resume: null },
    agent_name: `tb-${id}`,
    last_screen: null,
    ram_mb: null,
    created_at: at(24, 9),
    started_at: at(24, 9),
    ended_at: null,
    dispatch: true,
    project_id: projectId,
    button_id: null,
    by_itself: true,
    held: false,
    run_state: "ready",
    question: null,
    quick: [],
    verdict: { word: "BLOCKED", text: "3 changes wait for your yes.", needs: null, at: at(24, 9) },
    code: true,
    asleep: true,
    older: [],
    audit: "report",
    ...extra,
  };
}

let sessions: ReturnType<typeof report>[];
let places: ReturnType<typeof place>[];
let isNewModel: boolean;
let sent: { method: string; path: string; body: Extra }[];
let answerApprove: () => { status: number; body: Extra };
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

const AUDIT_BUTTON = { id: 6, name: "Prompt Audit", icon: "checks", kind: "audit", project_id: null, prompt: "/doctor prompt-audit", repeats: false, every_hours: 3, from: "10:00", until: "22:00", days: [true, true, true, true, true, false, false], last_run_at: at(24, 9), next_run_at: null };

function handleGet(path: string): unknown {
  switch (path) {
    case "/api/status":
      return { running: 0, queued: 0, waiting: 0, ram_free_percent: 36, max_running: null, min_free_percent: 12, sessions_ram_mb: 0, ram_estimate_mb: 500, room_for_runs: 4, ram_apps: [] };
    case "/api/sessions":
      return sessions;
    case "/api/projects":
      return [
        { id: SHOP, name: "Shop", folder: "/work/repos/shop", last_used_at: at(24, 9), prompts_this_month: 40, rules: "16 KB and 1 skill" },
        { id: DOCS, name: "Docs", folder: "/work/docs", last_used_at: at(24, 9), prompts_this_month: 3, rules: null },
      ];
    case "/api/buttons":
      return [AUDIT_BUTTON];
    case "/api/firstmate":
      return { session: null, updates: [] };
    case "/api/settings":
      return { model: "claude-opus-5-6", effort: "high", models: [{ id: "claude-opus-5-6", name: "Opus 5.6" }], efforts: ["high"] };
    case "/api/audit":
      return { model: "Opus 5.6", is_new_model: isNewModel, places };
    default:
      return path.endsWith("/report") ? { text: REPORT } : [];
  }
}

beforeEach(() => {
  window.location.hash = "";
  sources = [];
  sent = [];
  sessions = [];
  places = [];
  isNewModel = false;
  answerApprove = () => ({ status: 200, body: { ok: true } });
  vi.useFakeTimers({ toFake: ["Date"], now: new Date(2026, 11, 27, 16, 30) });
  vi.stubGlobal("EventSource", FakeEventSource);
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string, init?: { method?: string; body?: string }) => {
      const path = new URL(input, BASE).pathname;
      const method = init?.method ?? "GET";
      let answer: { status: number; body: unknown } = { status: 200, body: method === "GET" ? handleGet(path) : { ok: true, in_line: 1 } };
      if (method !== "GET") sent.push({ method, path, body: init?.body ? (JSON.parse(init.body) as Extra) : {} });
      if (path.endsWith("/approve")) answer = answerApprove();
      return Promise.resolve({ ok: answer.status < 400, status: answer.status, json: () => Promise.resolve(answer.body) });
    }),
  );
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function emit(topic: string) {
  await act(async () => {
    for (const source of sources) for (const listener of source.listeners.changed ?? []) listener({ data: topic });
  });
}

async function openAudit() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId("tab-audit"));
  await screen.findByRole("heading", { name: "Prompt Audit" });
  return user;
}

const row = (name: string) => screen.findByRole("row", { name: new RegExp(`^${name}`) });

describe("the prompt audit", () => {
  it("H26: shows each place with its rules, last check and result, and Audit All starts them all", async () => {
    places = [
      place(HOME, "Global Rules", "checked", { rules: "Global rules, 2 skills", checked_at: at(24, 9) }),
      place(SHOP, "Shop", "nothing_to_change", { checked_at: at(27, 16) }),
      place(DOCS, "Docs", "not_checked"),
    ];
    const user = await openAudit();
    const heads = screen.getAllByRole("columnheader").map((head) => head.textContent);
    expect(heads).toEqual(["Place", "Rules", "Last Check", "Result", "Action"]);
    expect(await row("Global Rules")).toHaveTextContent("Global RulesGlobal rules, 2 skills24 DecChecked");
    expect(await row("Shop")).toHaveTextContent("Shop2 KBToday 4 PMNothing to Change");
    expect(await row("Docs")).toHaveTextContent("Docs2 KBNot yetNot Checked");
    expect(screen.getByText("Two run at a time while RAM is free. Nothing changes before you approve it.")).toBeInTheDocument();
    expect(screen.queryByText(/You switched to a new model/)).toBeNull();
    await user.click(screen.getByRole("button", { name: "Audit All 3" }));
    expect(sent).toEqual([{ method: "POST", path: "/api/audit", body: {} }]);
  });

  it.each([
    ["in_line", "In Line"],
    ["checking", "Checking"],
    ["needs_yes", "Needs Your Yes"],
    ["changing", "Changing"],
    ["changed", "Changed"],
    ["failed", "Did Not Finish"],
  ])("H26: %s reads %s", async (result, words) => {
    places = [place(SHOP, "Shop", result)];
    await openAudit();
    expect(within(await row("Shop")).getByText(words)).toBeInTheDocument();
  });

  it("H26: a new model says that the last check was for the old one", async () => {
    isNewModel = true;
    places = [place(SHOP, "Shop", "not_checked", { checked_at: at(24, 9) })];
    await openAudit();
    expect(await screen.findByText("You switched to a new model. Your prompts were last checked for the old one.")).toBeInTheDocument();
  });

  it("H26: Audit All waits while every place is at work, and the list follows the board", async () => {
    places = [place(SHOP, "Shop", "in_line"), place(DOCS, "Docs", "checking")];
    await openAudit();
    expect(await screen.findByRole("button", { name: "Audit All 2" })).toBeDisabled();
    places = [place(SHOP, "Shop", "checking"), place(DOCS, "Docs", "nothing_to_change")];
    await emit("audit");
    await waitFor(async () => expect(await row("Docs")).toHaveTextContent("Nothing to Change"));
    expect(screen.getByRole("button", { name: "Audit All 2" })).toBeEnabled();
  });

  it("H26: Approve sends the yes for that place, and a refused one says why", async () => {
    places = [place(SHOP, "Shop", "needs_yes", { session_id: 81 }), place(DOCS, "Docs", "needs_yes", { session_id: 82 })];
    const user = await openAudit();
    await user.click(within(await row("Docs")).getByRole("button", { name: "Approve Docs" }));
    expect(sent).toEqual([{ method: "POST", path: `/api/audit/${DOCS}/approve`, body: {} }]);
    expect(await screen.findByText("Changes Approved")).toBeInTheDocument();
    answerApprove = () => ({ status: 409, body: { error: "there is no report to approve" } });
    await user.click(within(await row("Shop")).getByRole("button", { name: "Approve Shop" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("there is no report to approve");
  });

  it("H26: only a place that did not finish has Check Again, and it starts that place alone", async () => {
    places = [place(SHOP, "Shop", "failed"), place(DOCS, "Docs", "not_checked")];
    const user = await openAudit();
    expect(within(await row("Docs")).queryAllByRole("button")).toEqual([]);
    await user.click(within(await row("Shop")).getByRole("button", { name: "Check Again: Shop" }));
    expect(sent).toEqual([{ method: "POST", path: "/api/audit", body: { project_id: SHOP } }]);
  });

  it("H27: waiting reports are one row in Needs You and stay out of Ready to Read", async () => {
    sessions = [report(81, SHOP, "Prompt Audit: Shop"), report(82, DOCS, "Prompt Audit: Docs"), report(70, SHOP, "Release Notes", { audit: null })];
    places = [place(SHOP, "Shop", "needs_yes", { session_id: 81 }), place(DOCS, "Docs", "needs_yes", { session_id: 82 })];
    const user = userEvent.setup();
    render(<App />);
    const needs = await screen.findByRole("region", { name: "Needs You" });
    const need = await within(needs).findByTestId("audit-need");
    expect(need).toHaveTextContent("Prompt Audit");
    expect(need).toHaveTextContent("2 places have changes that wait for your yes.");
    expect(within(needs).queryByText("Nobody waits for you.")).toBeNull();
    expect(within(needs).getByText("1")).toBeInTheDocument();
    expect(screen.getByTestId("tab-home")).toHaveTextContent("Home1");
    expect(screen.getByText(/1 need you/)).toBeInTheDocument();
    const ready = screen.getByRole("region", { name: "Ready to Read" });
    expect(within(ready).getByTestId("run-70")).toBeInTheDocument();
    expect(within(ready).queryByText(/Prompt Audit/)).toBeNull();
    await user.click(within(need).getByRole("button", { name: "Open Prompt Audit" }));
    expect(await screen.findByRole("heading", { name: "Prompt Audit" })).toBeInTheDocument();
    expect(screen.getByTestId("tab-audit")).toHaveAttribute("aria-selected", "true");
  });

  it("H27: without a waiting report Home has no audit row", async () => {
    places = [place(SHOP, "Shop", "nothing_to_change")];
    render(<App />);
    expect(await screen.findByText("Nobody waits for you.")).toBeInTheDocument();
    expect(screen.queryByTestId("audit-need")).toBeNull();
    expect(screen.getByTestId("tab-home")).toHaveTextContent(/^Home$/);
  });

  it("H28: the card tells the last audit, its sheet has no project and no Repeat", async () => {
    places = [place(HOME, "Global Rules", "checked"), place(SHOP, "Shop", "checked")];
    const user = userEvent.setup();
    render(<App />);
    const card = await screen.findByTestId("button-6");
    expect(await within(card).findByText("24 Dec, 2 places")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Edit Prompt Audit" }));
    const sheet = await screen.findByRole("dialog", { name: "Prompt Audit" });
    expect(within(sheet).getByText("Every project with rules")).toBeInTheDocument();
    expect(within(sheet).queryByLabelText("Runs in")).toBeNull();
    expect(within(sheet).queryByText("Repeat")).toBeNull();
    await user.click(within(sheet).getByRole("button", { name: "Save Button" }));
    await waitFor(() => expect(sent).toEqual([expect.objectContaining({ method: "PATCH", path: "/api/buttons/6", body: expect.objectContaining({ project_id: null }) })]));
  });

  it("H29: the project list has one line about the rules of each project", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-projects"));
    expect(await screen.findByRole("columnheader", { name: "Rules" })).toBeInTheDocument();
    expect(within(await row("Shop")).getByText("16 KB and 1 skill")).toBeInTheDocument();
    expect(within(await row("Docs")).getByText("None")).toBeInTheDocument();
  });

  it("H30: a report opens with its whole text and Approve, without the buttons of a normal run", async () => {
    sessions = [report(81, SHOP, "Prompt Audit: Shop")];
    places = [place(SHOP, "Shop", "needs_yes", { session_id: 81 })];
    const user = await openAudit();
    await user.click(within(await row("Shop")).getByRole("button", { name: "Open Shop" }));
    const sheet = await screen.findByTestId("run-sheet");
    const text = await within(sheet).findByTestId("report");
    expect([...text.children].map((part) => part.textContent)).toEqual([
      "Verdict: BLOCKED. 3 changes wait for your yes.",
      "",
      "Changes\n1. CLAUDE.md:3 old model: an old model name.\n2. <b>rules.md</b> line 9: 2 * 3 * 4 and a rule twice.",
      "- old\n\n+ **new**\n",
      "That is all.",
    ]);
    expect([...text.querySelectorAll("b")].map((part) => part.textContent)).toEqual(["Changes", "CLAUDE.md:3"]);
    expect([...text.querySelectorAll("code")].map((part) => part.textContent)).toEqual(["old model"]);
    expect(text.querySelectorAll("hr")).toHaveLength(1);
    expect(within(sheet).getByRole("button", { name: "Overview" })).toHaveAttribute("aria-pressed", "true");
    for (const name of ["Commit and Push", "Continue"]) expect(within(sheet).queryByRole("button", { name })).toBeNull();
    expect(within(sheet).queryByLabelText("Move to another project")).toBeNull();
    expect(within(sheet).getByLabelText("Message")).toBeInTheDocument();
    await user.click(within(sheet).getByRole("button", { name: "Approve" }));
    expect(sent).toEqual([{ method: "POST", path: `/api/audit/${SHOP}/approve`, body: {} }]);
    expect(await screen.findByText("Changes Approved")).toBeInTheDocument();
    expect(within(sheet).getByRole("button", { name: "Overview" })).toHaveAttribute("aria-pressed", "true");
    await user.type(within(sheet).getByLabelText("Message"), "yes, but only 1");
    await user.click(within(sheet).getByRole("button", { name: "Send" }));
    await waitFor(() => expect(within(sheet).getByRole("button", { name: "Terminal" })).toHaveAttribute("aria-pressed", "true"));
    expect(sent.at(-1)).toEqual({ method: "POST", path: "/api/sessions/81/send", body: { text: "yes, but only 1" } });
  });

  it("H31: a report whose place is in line can be read, but not approved again", async () => {
    sessions = [report(81, SHOP, "Prompt Audit: Shop")];
    places = [place(SHOP, "Shop", "in_line", { session_id: 81 }), place(DOCS, "Docs", "in_line")];
    const user = await openAudit();
    expect(within(await row("Docs")).queryByRole("button")).toBeNull();
    await user.click(within(await row("Shop")).getByRole("button", { name: "Open Shop" }));
    const sheet = await screen.findByTestId("run-sheet");
    expect(await within(sheet).findByTestId("report")).toBeInTheDocument();
    expect(within(sheet).queryByRole("button", { name: "Approve" })).toBeNull();
    expect(within(sheet).getByText(/This place is in line/)).toBeInTheDocument();
  });

  it("H30: while it still checks there is nothing to approve", async () => {
    sessions = [report(81, SHOP, "Prompt Audit: Shop", { run_state: "working", state: "working", verdict: null, asleep: false })];
    places = [place(SHOP, "Shop", "checking", { session_id: 81 })];
    const user = await openAudit();
    await user.click(within(await row("Shop")).getByRole("button", { name: "Open Shop" }));
    const sheet = await screen.findByTestId("run-sheet");
    for (const name of ["Approve", "Commit and Push", "Continue"]) expect(within(sheet).queryByRole("button", { name })).toBeNull();
    expect(within(sheet).getByLabelText("Message")).toBeInTheDocument();
  });
});
