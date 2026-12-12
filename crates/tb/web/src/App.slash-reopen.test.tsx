import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({ default: () => <div data-testid="terminal" /> }));

const SESSION = {
  id: 1, title: "Fix login", group_id: 1, phase: "working", repo: "/work/repos/shop", queued: false, stopped: false,
  closed: false, waiting: false, state: "working", job_id: null, scope: null, priority: 0, branch: "tb/1",
  worktree: "/work/wt/tb/1", agent_name: "tb-1", claude_session_id: null, claude_session_ids: [], pages: [],
  error: null, ram_mb: null, ram_peak_mb: null, ram_estimate_mb: null, eta: null, last_screen: null,
  copy: { focus: "herdr agent focus tb-1", resume: null },
};

let fetchMock: ReturnType<typeof vi.fn>;

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

beforeEach(() => {
  fetchMock = vi.fn((input: string, init?: { method?: string }) => {
    const url = new URL(input, "http://127.0.0.1:7777");
    if (init?.method && init.method !== "GET") return reply({ ok: true });
    switch (url.pathname) {
      case "/api/status":
        return reply({ running: 1, queued: 0, waiting: 0, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 1000 });
      case "/api/sessions":
        return reply([SESSION]);
      case "/api/groups":
        return reply([{ id: 1, name: "shop", folders: ["/work/repos/shop"], running: 1, queued: 0, waiting: 0 }]);
      case "/api/firstmate":
        return reply({ session: null, updates: [] });
      case "/api/skills":
        return reply([{ name: "handoff", description: "End-of-session handoff.", source: "user" }]);
      default:
        return reply([]);
    }
  });
  vi.stubGlobal("fetch", fetchMock);
  vi.stubGlobal("EventSource", class { addEventListener() {} removeEventListener() {} close() {} });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

it("S5: after Escape closes the list and the message is sent, a new / opens the list again", async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId("card-1"));
  const detail = await screen.findByTestId("detail");
  const box = within(detail).getByLabelText("Message to the session");
  await user.type(box, "/han");
  await within(detail).findByRole("listbox", { name: "Skills" });
  await user.keyboard("{Escape}{Enter}");
  await waitFor(() => expect(box).toHaveValue(""));
  await user.type(box, "/");
  expect(await within(detail).findByRole("listbox", { name: "Skills" })).toBeInTheDocument();
});
