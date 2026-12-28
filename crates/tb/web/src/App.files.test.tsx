import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: (props: { sessionId?: number; pane?: string }) => (
    <div className="terminal-host" data-testid="terminal">
      terminal {props.sessionId ?? props.pane}
      <textarea />
    </div>
  ),
}));

const NOW = Math.floor(new Date(2026, 11, 28, 16, 30).getTime() / 1000);
const FILES_OF = "/api/files/of";
const LOAD_WAIT_MS = 250;

type Extra = Record<string, unknown>;
type Reply = { ok: boolean; status: number; json: () => Promise<unknown> };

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
    activity: null,
    background: [],
    job_id: null,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    copy: { focus: null, resume: null },
    last_screen: null,
    ram_mb: 210,
    eta: null,
    created_at: NOW - 600,
    started_at: NOW - 600,
    ended_at: null,
    ...extra,
  };
}

function run(id: number, title: string) {
  return session(id, title, { dispatch: true, project_id: 3, run_state: "working", quick: [], verdict: null, older: [] });
}

function file(id: number, kind: string, title: string, extra: Extra = {}) {
  return { id, kind, title, folder: "shop/docs", path: `/work/repos/shop/docs/${id}.${kind}`, at: NOW - 60 * id, ...extra };
}

function reply(body: unknown, status = 200): Promise<Reply> {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

let sessions: ReturnType<typeof session>[];
let panes: Extra[];
let answerFiles: (search: string) => Promise<Reply>;
let answerOpen: () => Promise<Reply>;
let asked: string[];
let sent: string[];
let changedListeners: ((event: { data: string }) => void)[];

function answerGet(path: string): unknown {
  switch (path) {
    case "/api/status":
      return { running: 1, queued: 0, waiting: 0, ram_free_percent: 36, max_running: null, min_free_percent: 12, sessions_ram_mb: 210, ram_estimate_mb: 500 };
    case "/api/sessions":
      return sessions;
    case "/api/herdr":
      return panes;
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
  sessions = [run(1, "Clean up")];
  panes = [];
  answerFiles = () => reply([file(1, "md", "Login plan"), file(2, "csv", "All orders")]);
  answerOpen = () => reply({ ok: true });
  asked = [];
  sent = [];
  changedListeners = [];
  vi.stubGlobal(
    "EventSource",
    class {
      addEventListener(name: string, listener: (event: { data: string }) => void) {
        if (name === "changed") changedListeners.push(listener);
      }
      close() {}
    },
  );
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string, init?: { method?: string }) => {
      const { pathname: path, search } = new URL(input, "http://127.0.0.1:7777");
      if ((init?.method ?? "GET") !== "GET") {
        sent.push(`${init?.method} ${path}`);
        return answerOpen();
      }
      asked.push(path + search);
      return path === FILES_OF ? answerFiles(search) : reply(answerGet(path));
    }),
  );
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const askedForFiles = () => asked.filter((path) => path.startsWith(FILES_OF));
const queryFilesButton = () => screen.queryByRole("button", { name: /^Files/ });
const findFilesButton = (count: number) => screen.findByRole("button", { name: `Files ${count}` });
const queryList = () => screen.queryByRole("group", { name: "Files" });
const getList = () => within(screen.getByRole("group", { name: "Files" }));

async function openScreen(name: "home" | "board") {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId(`tab-${name}`));
  return user;
}

async function openRun() {
  const user = await openScreen("home");
  await user.click(await screen.findByTestId("run-1"));
  await screen.findByTestId("run-sheet");
  return user;
}

async function emit(topic: string) {
  await act(async () => changedListeners.forEach((listener) => listener({ data: topic })));
}

describe("the files of an agent", () => {
  it.each([
    { popup: "run-sheet", screenName: "home" as const, opener: "run-1", query: "?session=1", tabs: "group" },
    { popup: "pane-sheet", screenName: "home" as const, opener: "pane-w9:p1", query: "?pane=w9%3Ap1", tabs: "group" },
    { popup: "detail", screenName: "board" as const, opener: "card-2", query: "?session=2", tabs: "tablist" },
  ])("F1: $popup has Files with its number right after the tabs, on every view, and the list opens over the terminal", async ({ popup, screenName, opener, query, tabs }) => {
    sessions = [run(1, "Clean up"), session(2, "Export page")];
    panes = [{ pane: "w9:p1", cwd: "/work/repos/shop", title: "Fix the login", state: "working", project_id: 3 }];
    const user = await openScreen(screenName);
    const place = await screen.findByTestId(opener);
    await user.click(within(place).queryByText(/Fix the login|Export page/) ?? place);
    const sheet = within(await screen.findByTestId(popup));
    const button = await sheet.findByRole("button", { name: "Files 2" });
    const views = sheet.getByRole(tabs, { name: /view$/ });
    expect(views.nextElementSibling?.contains(button)).toBe(true);
    expect(askedForFiles()).toEqual([`${FILES_OF}${query}`]);
    for (const view of within(views).getAllByText(/./, { selector: "button" })) {
      await user.click(view);
      expect(button).toBeVisible();
    }
    await user.click(within(views).getByText("Terminal"));
    await user.click(button);
    expect(getList().getAllByRole("listitem")).toHaveLength(2);
    expect(sheet.getByTestId("terminal")).toBeVisible();
  });

  it("F2: a row names its file, md and pdf open in a new tab, the others open on the Mac and an error stays in the list", async () => {
    answerFiles = () =>
      reply([file(4, "md", "Login plan"), file(5, "pdf", "Invoice", { at: NOW - 86_400 }), file(6, "csv", "All orders"), file(7, "docx", "Letter"), file(8, "xlsx", "Costs")]);
    const user = await openRun();
    await user.click(await findFilesButton(5));
    expect(getList().getAllByRole("listitem").map((row) => row.textContent)).toEqual([
      "MDLogin planshop/docs4:26 PM",
      "PDFInvoiceshop/docsYesterday 4:30 PM",
      "CSVAll ordersshop/docs4:24 PM",
      "DOCXLettershop/docs4:23 PM",
      "XLSXCostsshop/docs4:22 PM",
    ]);
    const links = getList().getAllByRole("link");
    expect(links.map((link) => link.getAttribute("href"))).toEqual(["/api/files/4", "/api/files/5"]);
    for (const link of links) {
      expect(link).toHaveAttribute("target", "_blank");
      expect(link).toHaveAttribute("rel", "noopener noreferrer");
    }
    expect(links[0]).toHaveAttribute("title", "/work/repos/shop/docs/4.md");
    expect(getList().getAllByRole("button").map((row) => row.title)).toEqual(["/work/repos/shop/docs/6.csv", "/work/repos/shop/docs/7.docx", "/work/repos/shop/docs/8.xlsx"]);

    answerOpen = () => reply({ error: "The file is gone" }, 404);
    await user.click(getList().getByRole("button", { name: /All orders/ }));
    expect(await getList().findByRole("alert")).toHaveTextContent("The file is gone");
    answerOpen = () => reply({ ok: true });
    await user.click(getList().getByRole("button", { name: /Costs/ }));
    await waitFor(() => expect(queryList()).toBeNull());
    expect(sent).toEqual(["POST /api/files/6/open", "POST /api/files/8/open"]);
  });

  it("F3: no files means no button, and Escape still closes the popup", async () => {
    answerFiles = () => reply([]);
    const user = await openRun();
    await waitFor(() => expect(askedForFiles()).toHaveLength(1));
    expect(queryFilesButton()).toBeNull();
    answerFiles = () => reply([file(1, "md", "Login plan")]);
    await emit("files");
    await user.click(await findFilesButton(1));
    await waitFor(() => expect(askedForFiles()).toHaveLength(3));
    answerFiles = () => reply([]);
    await emit("files");
    await waitFor(() => expect(queryFilesButton()).toBeNull());
    expect(queryList()).toBeNull();
    await user.keyboard("{Escape}");
    expect(screen.queryByTestId("run-sheet")).toBeNull();
  });

  it("F3: a failed request keeps the list, says so and asks again by itself", async () => {
    answerFiles = () => reply({ error: "broken" }, 500);
    const user = await openRun();
    await waitFor(() => expect(askedForFiles()).toHaveLength(1));
    expect(queryFilesButton()).toBeNull();
    answerFiles = () => reply([file(1, "md", "Login plan")]);
    const button = await screen.findByRole("button", { name: "Files 1" }, { timeout: 3000 });
    await user.click(button);
    expect(getList().queryByRole("alert")).toBeNull();
    answerFiles = () => reply({ error: "broken" }, 500);
    await emit("files");
    expect(await getList().findByRole("alert")).toHaveTextContent("The newest files did not load");
    expect(getList().getByRole("link", { name: /Login plan/ })).toBeVisible();
    answerFiles = () => reply([file(3, "pdf", "Invoice"), file(1, "md", "Login plan")]);
    await screen.findByRole("button", { name: "Files 2" }, { timeout: 3000 });
    expect(getList().queryByRole("alert")).toBeNull();
  });

  it("F4: Escape, a click outside and opening a file close only the list", async () => {
    const user = await openRun();
    const button = await findFilesButton(2);
    fireEvent.click(button);
    await user.keyboard("{Escape}");
    expect(queryList()).toBeNull();
    expect(button).toHaveFocus();

    await user.click(button);
    await user.tab();
    expect(getList().getByRole("link", { name: /Login plan/ })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(queryList()).toBeNull();
    expect(button).toHaveFocus();

    await user.click(button);
    const field = screen.getByTestId("terminal").querySelector("textarea")!;
    await user.click(field);
    expect(queryList()).toBeNull();
    expect(field).toHaveFocus();

    await user.click(button);
    await user.click(screen.getByTestId("sheet-scrim"));
    expect(queryList()).toBeNull();
    expect(screen.getByTestId("run-sheet")).toBeVisible();

    await user.click(button);
    act(() => screen.getByRole("button", { name: "Close" }).focus());
    await user.keyboard("{Escape}");
    expect(queryList()).toBeNull();
    expect(screen.getByTestId("run-sheet")).toBeVisible();

    await user.click(button);
    await user.click(getList().getByRole("link", { name: /Login plan/ }));
    expect(queryList()).toBeNull();
    expect(button).toHaveFocus();
    expect(screen.getByTestId("run-sheet")).toBeVisible();
    await user.keyboard("{Escape}");
    expect(screen.queryByTestId("run-sheet")).toBeNull();
  });

  it("F5: a new file changes the number by itself and loads nothing else, and opening the list asks again", async () => {
    const user = await openRun();
    await findFilesButton(2);
    await act(async () => void (await new Promise((resolve) => setTimeout(resolve, LOAD_WAIT_MS))));
    asked = [];
    answerFiles = () => reply([file(3, "pdf", "Invoice"), file(1, "md", "Login plan"), file(2, "csv", "All orders")]);
    await emit("files");
    const button = await findFilesButton(3);
    await act(async () => void (await new Promise((resolve) => setTimeout(resolve, LOAD_WAIT_MS))));
    expect(asked).toEqual([`${FILES_OF}?session=1`]);
    answerFiles = () => reply([file(4, "md", "Newest")]);
    await user.click(button);
    await findFilesButton(1);
    expect(getList().getAllByRole("link").map((link) => link.getAttribute("href"))).toEqual(["/api/files/4"]);
    expect(asked).toHaveLength(2);
  });

  it("F5: another agent in the same popup never shows the files of the one before", async () => {
    sessions = [
      session(1, "Export", { orchestrator: true, workers: [{ id: 2, title: "Export page", phase: "working", state: "working", stopped: false, waiting: false }] }),
      session(2, "Export page", { parent: { id: 1, title: "Export" } }),
    ];
    const user = await openScreen("board");
    await user.click(within(await screen.findByTestId("card-1")).getByText("Export"));
    await user.click(await findFilesButton(2));
    await waitFor(() => expect(askedForFiles()).toHaveLength(2));
    const waiting = new Map<string, (answer: Reply) => void>();
    answerFiles = (search) => new Promise((resolve) => waiting.set(search, resolve));
    await emit("files");
    await user.click(screen.getByTestId("worker-2"));
    expect(await screen.findByRole("heading", { name: "Export page" })).toBeVisible();
    expect(queryFilesButton()).toBeNull();
    const answer = async (search: string, files: Extra[]) => act(async () => waiting.get(search)!(await reply(files)));
    await answer("?session=2", [file(9, "md", "Page notes")]);
    await answer("?session=1", [file(1, "md", "Login plan"), file(2, "csv", "All orders")]);
    await user.click(await findFilesButton(1));
    expect(getList().getAllByRole("link").map((link) => link.getAttribute("href"))).toEqual(["/api/files/9"]);
  });
});
