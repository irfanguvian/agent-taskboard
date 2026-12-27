import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number; pane?: string }) => <div data-testid="terminal">terminal {props.sessionId ?? props.pane}</div>,
}));

const NOW = Math.floor(Date.now() / 1000);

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
    copy: { focus: `herdr agent focus tb-${id}`, resume: null },
    ...extra,
  };
}

const USER_SKILLS = [
  { name: "grill-with-docs", description: "Grill with the docs open.", source: "user" },
  { name: "grilling", description: "Grill the user about a plan.", source: "user" },
  { name: "handoff", description: "End-of-session handoff.", source: "user" },
];

let sessions: ReturnType<typeof session>[];
let fetchMock: ReturnType<typeof vi.fn>;
let failMateMessage: boolean;

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function urlsOf(path: string) {
  return fetchMock.mock.calls
    .map((call: unknown[]) => new URL(call[0] as string, "http://127.0.0.1:7777"))
    .filter((url: URL) => url.pathname === path);
}

function posted(path: string) {
  return fetchMock.mock.calls.filter((call: unknown[]) => {
    const [input, init] = call as [string, { method?: string } | undefined];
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
  failMateMessage = false;
  sessions = [session(1, "Fix login", "working"), session(5, "First mate", "planning", { first_mate: true, repo: "/data/firstmate" })];
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    if (init?.method === "POST" && url.pathname === "/api/firstmate") return reply(sessions[1]);
    if (init?.method === "POST" && url.pathname === "/api/firstmate/message") {
      return failMateMessage ? reply({ error: "herdr agent prompt failed" }, 500) : reply(sessions[1]);
    }
    if (url.pathname === "/api/guess") return reply({ state: "sure", project_id: 3, three: [3], risky: false, votes: 2 });
    if (url.pathname === "/api/go") return reply({ session: { ...sessions[0], dispatch: true, project_id: 3 }, others: [] });
    if (init?.method && init.method !== "GET") return reply({ ok: true });
    switch (url.pathname) {
      case "/api/status":
        return reply({ running: 1, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 1000 });
      case "/api/sessions":
        return reply(sessions);
      case "/api/history":
        return reply([]);
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0 }]);
      case "/api/jobs":
        return reply([]);
      case "/api/firstmate":
        return reply({
          session: sessions[1],
          updates: [
            { text: "Filed 3 sessions.", at: NOW, author: "mate" },
            { text: "approve, go", at: NOW - 30, author: "you" },
          ],
        });
      case "/api/reminders":
        return reply([]);
      case "/api/projects":
        return reply([{ id: 3, name: "Shop", folder: "/work/repos/shop", last_used_at: NOW, prompts_this_month: 1 }]);
      case "/api/herdr":
        return reply([]);
      case "/api/skills":
        return url.searchParams.get("repo") === "/work/repos/shop"
          ? reply([...USER_SKILLS, { name: "deploy-shop", description: "Ship the shop.", source: "repo" }])
          : reply(USER_SKILLS);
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

async function openNew() {
  const user = userEvent.setup();
  render(<App />);
  await screen.findByTestId("card-1");
  await user.click(screen.getByRole("button", { name: "New" }));
  return { user, dialog: await screen.findByRole("dialog", { name: "New" }) };
}

function optionNames(list: HTMLElement) {
  return within(list).getAllByRole("option").map((option) => option.querySelector("[data-skill-name]")?.textContent);
}

describe("Slash skills in prompt boxes", () => {
  it("S1: typing / in the New prompt lists skills for the repo, filters as you type, Enter inserts the skill", async () => {
    const { user, dialog } = await openNew();
    await user.type(within(dialog).getByLabelText("Repo folder"), "/work/repos/shop");
    const prompt = within(dialog).getByLabelText("Prompt");
    await user.type(prompt, "/");
    const list = await within(dialog).findByRole("listbox", { name: "Skills" });
    expect(optionNames(list)).toEqual(["/grill-with-docs", "/grilling", "/handoff", "/deploy-shop"]);
    expect(urlsOf("/api/skills").at(-1)?.searchParams.get("repo")).toBe("/work/repos/shop");
    expect(within(list).getByRole("option", { name: /grilling/ })).toHaveTextContent("Grill the user about a plan.");

    await user.type(prompt, "gr");
    expect(optionNames(within(dialog).getByRole("listbox", { name: "Skills" }))).toEqual(["/grill-with-docs", "/grilling"]);
    await user.keyboard("{ArrowDown}{Enter}");
    expect(prompt).toHaveValue("/grilling ");
    expect(within(dialog).queryByRole("listbox", { name: "Skills" })).toBeNull();

    await user.type(within(dialog).getByLabelText("Title"), "Plan it");
    await user.type(prompt, "the login fix");
    await user.click(within(dialog).getByRole("button", { name: "Create session" }));
    await waitFor(() => expect(bodyOf("/api/sessions")).toEqual({ title: "Plan it", repo: "/work/repos/shop", prompt: "/grilling the login fix", orchestrator: true }));
  });

  it("S2: a / inside a word shows no list, and Escape closes the list without closing the sheet", async () => {
    const { user, dialog } = await openNew();
    const prompt = within(dialog).getByLabelText("Prompt");
    await user.type(prompt, "src/app");
    expect(within(dialog).queryByRole("listbox", { name: "Skills" })).toBeNull();
    await user.type(prompt, " /han");
    const list = await within(dialog).findByRole("listbox", { name: "Skills" });
    expect(optionNames(list)).toEqual(["/handoff"]);
    await user.keyboard("{Escape}");
    expect(within(dialog).queryByRole("listbox", { name: "Skills" })).toBeNull();
    expect(screen.getByRole("dialog", { name: "New" })).toBeInTheDocument();
    expect(prompt).toHaveValue("src/app /han");
  });

  it("S3: the command line lists skills too; Tab inserts and ⌘Enter then sends", async () => {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByTestId("tab-home"));
    const box = screen.getByLabelText("What should an agent do?");
    await user.type(box, "/hand");
    const list = await screen.findByRole("listbox", { name: "Skills" });
    expect(optionNames(list)).toEqual(["/handoff"]);
    await user.keyboard("{Tab}");
    expect(box).toHaveValue("/handoff ");
    await user.type(box, "now{Meta>}{Enter}{/Meta}");
    await waitFor(() => expect(posted("/api/go")).toHaveLength(1));
    expect(bodyOf("/api/go")).toEqual(expect.objectContaining({ text: "/handoff now", project_id: 3 }));
  });

  it("S4: the New sheet has no Let First mate plan it switch", async () => {
    const { dialog } = await openNew();
    expect(within(dialog).queryByRole("switch")).toBeNull();
    expect(within(dialog).queryByText("Let First mate plan it")).toBeNull();
  });
});
