import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({ default: () => <div /> }));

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
    waiting_source: null,
    state: "working",
    job_id: null,
    priority: 0,
    agent_name: `tb-${id}`,
    claude_session_id: null,
    claude_session_ids: [],
    pages: [],
    error: null,
    ram_mb: null,
    eta: null,
    workers: [],
    copy: { focus: null, resume: null },
    ...extra,
  };
}

const NOW = Math.floor(Date.now() / 1000);
let postReply: () => Promise<unknown>;
let timeline: unknown[];
let fetchMock: ReturnType<typeof vi.fn>;

class FakeEventSource {
  addEventListener() {}
  close() {}
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function postedUrls() {
  return fetchMock.mock.calls.filter((call) => call[1]?.method === "POST").map((call) => call[0]);
}

beforeEach(() => {
  timeline = [];
  postReply = () => reply({ ok: true });
  const worker = { id: 2, title: "Export API", phase: "working", state: "working", stopped: false, waiting: false };
  const sessions = [
    session(1, "CSV export", { workers: [worker] }),
    session(2, "Export API", { parent: { id: 1, title: "CSV export" } }),
    session(5, "Vendor form", { phase: "backlog", stopped: true, paused: true, paused_at: NOW, pause_note: "vendor reply", paused_phase: "working" }),
  ];
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    if (init?.method === "POST") return postReply();
    const { pathname } = new URL(input, "http://127.0.0.1:7777");
    if (pathname.endsWith("/timeline")) return reply(timeline);
    switch (pathname) {
      case "/api/status":
        return reply({ running: 2, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      case "/api/sessions":
        return reply(sessions);
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: [], running: 2, queued: 0, waiting: 0 }]);
      case "/api/firstmate":
        return reply({ session: null, updates: [] });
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

async function openPauseForm() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(within(await screen.findByTestId("card-1")).getByText("CSV export"));
  const detail = await screen.findByTestId("detail");
  await user.click(within(detail).getByRole("button", { name: "Pause" }));
  await user.type(within(detail).getByLabelText("Waiting for"), "vendor reply");
  return { user, detail };
}

describe("pause form", () => {
  it("a failed pause keeps the form and its text, a good one closes it and keeps focus in the sheet", async () => {
    const { user, detail } = await openPauseForm();
    postReply = () => reply({ error: "session 1 cannot be paused" }, 400);
    await user.click(within(detail).getByRole("button", { name: "Pause Ticket" }));
    expect(await within(detail).findByRole("alert")).toHaveTextContent("session 1 cannot be paused");
    expect(within(detail).getByLabelText("Waiting for")).toHaveValue("vendor reply");

    postReply = () => reply({ ok: true });
    await user.click(within(detail).getByRole("button", { name: "Pause Ticket" }));
    await waitFor(() => expect(within(detail).queryByLabelText("Waiting for")).toBeNull());
    expect(detail).toContainElement(document.activeElement as HTMLElement);
  });

  it("the form stays with its own ticket", async () => {
    const { user, detail } = await openPauseForm();
    await user.click(within(detail).getByTestId("worker-2"));
    await waitFor(() => expect(within(detail).getByRole("heading", { level: 2 })).toHaveTextContent("Export API"));
    expect(within(detail).queryByLabelText("Waiting for")).toBeNull();
    await user.click(within(detail).getByRole("button", { name: "Pause" }));
    expect(within(detail).getByLabelText("Waiting for")).toHaveValue("");
    await user.click(within(detail).getByRole("button", { name: "Cancel" }));
    expect(postedUrls()).toEqual([]);
  });
});

describe("paused card", () => {
  it("Resume is disabled while it runs and a failure stays on the board", async () => {
    let finish: () => void = () => {};
    postReply = () => new Promise((resolve) => (finish = () => resolve(reply({ error: "no room for session 5" }, 400))));
    const user = userEvent.setup();
    render(<App />);
    const button = within(await screen.findByTestId("card-5")).getByRole("button", { name: "Resume" });
    await user.click(button);
    expect(button).toBeDisabled();
    finish();
    await waitFor(() => expect(button).toBeEnabled());
    expect(screen.getByRole("alert")).toHaveTextContent("no room for session 5");
    expect(postedUrls()).toEqual(["/api/sessions/5/resume"]);
  });

  it("What Happened tells the pause with and without a note", async () => {
    timeline = [
      { at: NOW, kind: "paused", detail: "vendor reply", session: null },
      { at: NOW - 60, kind: "paused", detail: "", session: null },
    ];
    const user = userEvent.setup();
    render(<App />);
    await user.click(within(await screen.findByTestId("card-5")).getByText("Vendor form"));
    const detail = await screen.findByTestId("detail");
    await user.click(within(detail).getByRole("tab", { name: "Overview" }));
    const story = within(detail).getByRole("region", { name: "What Happened" });
    expect(await within(story).findByText("Paused: waiting for vendor reply")).toBeInTheDocument();
    expect(within(story).getByText("Paused")).toBeInTheDocument();
  });
});
