import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({
  default: () => <div data-testid="terminal" />,
}));

const NOW = Math.floor(Date.now() / 1000);

function session(id: number, title: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    group_id: 1,
    phase: "working",
    repo: "/work/repos/shop",
    queued: false,
    stopped: false,
    closed: false,
    waiting: false,
    state: "working",
    job_id: null,
    scope: null,
    priority: 0,
    branch: null,
    worktree: null,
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
    copy: { focus: null, resume: null },
    ...extra,
  };
}

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

let fetchMock: ReturnType<typeof vi.fn>;

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function posted(path: string) {
  return fetchMock.mock.calls.filter((call: unknown[]) => {
    const [input, init] = call as [string, { method?: string } | undefined];
    return Boolean(init?.method && init.method !== "GET") && new URL(input, "http://127.0.0.1:7777").pathname === path;
  });
}

function lastBody(path: string) {
  const calls = posted(path);
  expect(calls.length).toBeGreaterThan(0);
  return JSON.parse((calls[calls.length - 1][1] as { body: string }).body);
}

beforeEach(() => {
  const mate = session(13, "First mate", { first_mate: true, repo: "/data/firstmate", state: "idle" });
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    if (init?.method && init.method !== "GET") return reply({ ok: true, id: 20 });
    switch (url.pathname) {
      case "/api/sessions":
        return reply([session(1, "CSV export", { orchestrator: true }), mate]);
      case "/api/status":
        return reply({ running: 2, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0 }]);
      case "/api/firstmate":
        return reply({
          session: mate,
          updates: [
            { text: "Part 2 is Final", at: NOW, author: "mate" },
            { text: "what is waiting?", at: NOW - 60, author: "you" },
          ],
        });
      case "/api/folders":
        return reply(
          url.searchParams.get("q") === "harbor"
            ? [
                { path: "/Users/me/Documents/northwind/harbor", known: true },
                { path: "/Users/me/Documents/northwind/harbor-api", known: false },
              ]
            : [],
        );
      default:
        return reply([]);
    }
  });
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("Ask bubble and New folder", () => {
  it("U24 A5: the Ask bubble shows the First mate chat and sends a question through the First mate message API only", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("button", { name: "Ask about sessions" }));
    const popup = await screen.findByRole("dialog", { name: "Ask" });
    const messages = within(popup).getAllByTestId("mate-message");
    expect(messages.map((message) => message.textContent)).toEqual([
      expect.stringContaining("what is waiting?"),
      expect.stringContaining("Part 2 is Final"),
    ]);
    const box = within(popup).getByLabelText("Question");
    await user.type(box, "what is running?{Enter}");
    await waitFor(() => expect(lastBody("/api/firstmate/message")).toEqual({ text: "what is running?" }));
    await waitFor(() => expect(box).toHaveValue(""));
    expect(posted("/api/stop-all")).toHaveLength(0);
    expect(posted("/api/jobs")).toHaveLength(0);
  });

  it("U24 A6: New creates an orchestrator with Title and Prompt only", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("button", { name: "New" }));
    const dialog = await screen.findByRole("dialog", { name: "New" });
    await user.type(within(dialog).getByLabelText("Title"), "Plan it");
    await user.type(within(dialog).getByLabelText("Prompt"), "Find the repo and fix login");
    await user.click(within(dialog).getByRole("button", { name: "Create session" }));
    await waitFor(() =>
      expect(lastBody("/api/sessions")).toEqual({ title: "Plan it", prompt: "Find the repo and fix login", orchestrator: true }),
    );
  });

  it("U24 A7: typing in Repo folder searches folders; picking one fills the field and is sent", async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByTestId("card-1");
    await user.click(screen.getByRole("button", { name: "New" }));
    const dialog = await screen.findByRole("dialog", { name: "New" });
    await user.type(within(dialog).getByLabelText("Title"), "Fix harbor");
    await user.type(within(dialog).getByLabelText("Repo folder"), "harbor");
    const option = await within(dialog).findByRole("option", { name: /northwind\/harbor-api/ });
    await waitFor(() =>
      expect(
        fetchMock.mock.calls.some((call: unknown[]) => String(call[0]).includes("/api/folders?q=harbor")),
      ).toBe(true),
    );
    await user.click(option);
    expect(within(dialog).getByLabelText("Repo folder")).toHaveValue("/Users/me/Documents/northwind/harbor-api");
    await user.type(within(dialog).getByLabelText("Prompt"), "Fix it");
    await user.click(within(dialog).getByRole("button", { name: "Create session" }));
    await waitFor(() =>
      expect(lastBody("/api/sessions")).toEqual({
        title: "Fix harbor",
        repo: "/Users/me/Documents/northwind/harbor-api",
        prompt: "Fix it",
        orchestrator: true,
      }),
    );
  });
});
