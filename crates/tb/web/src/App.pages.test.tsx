import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

vi.mock("./Terminal", () => ({ default: () => <div data-testid="terminal" /> }));

const ANSWER = "http://127.0.0.1:4387/session/a7c07bc3b984529c";
let pages: unknown;

class FakeEventSource {
  constructor(public url: string) {}
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

function reply(body: unknown, status = 200) {
  return Promise.resolve({ ok: status < 400, status, json: () => Promise.resolve(body) });
}

function entry(id: string, title: string, kind: string, group: string, at: number, extra: Record<string, unknown> = {}) {
  return {
    id,
    title,
    kind,
    state: "saved",
    waiting: false,
    at,
    group,
    session_id: null,
    session_title: null,
    url: id.startsWith("p") ? `/api/pages/${id.slice(1)}` : `/api/lavish/${id.slice(1)}`,
    answer_url: null,
    ...extra,
  };
}

beforeEach(() => {
  pages = [
    entry("l0123456789abcdef", "Loose mock", "page", "Other", 300),
    entry("p12", "Login verdict", "verdict", "shop", 200, { session_id: 4, session_title: "Fix login" }),
    entry("p11", "Login plan", "plan", "shop", 100, {
      session_id: 4,
      session_title: "Fix login",
      state: "live",
      waiting: true,
      answer_url: ANSWER,
    }),
  ];
  vi.stubGlobal(
    "fetch",
    vi.fn((input: string) => {
      const path = new URL(input, "http://127.0.0.1:7777").pathname;
      if (path === "/api/pages") return pages === null ? reply({ error: "broken" }, 500) : reply(pages);
      if (path === "/api/sessions/4")
        return reply({ id: 4, title: "Fix login", group_id: 1, phase: "done", repo: "/r", closed: true, pages: [], claude_session_ids: [], claude_session_id: null, copy: { focus: null, resume: null }, last_screen: "bye" });
      if (path === "/api/status")
        return reply({ running: 0, queued: 0, waiting: 1, ram_free_percent: 40, max_running: 3, min_free_percent: 25, sessions_ram_mb: 0, ram_estimate_mb: 0 });
      if (path === "/api/firstmate") return reply({ session: null, updates: [] });
      return reply([]);
    }),
  );
  vi.stubGlobal("EventSource", FakeEventSource);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

async function openPages() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByTestId("tab-pages"));
  return user;
}

function shownRows() {
  return screen.queryAllByTestId(/^page-(p|l)/).map((row) => row.dataset.testid);
}

describe("Pages tab", () => {
  it("S5: pages sit under their project, the project that needs you first, and the top page is previewed safely", async () => {
    await openPages();
    const shop = await screen.findByRole("region", { name: "shop" });
    expect(within(shop).getAllByTestId(/^page-p/).map((row) => row.dataset.testid)).toEqual(["page-p12", "page-p11"]);
    expect(within(screen.getByRole("region", { name: "Other" })).getByTestId("page-l0123456789abcdef")).toHaveTextContent("Loose mock");
    expect(shownRows()).toEqual(["page-p12", "page-p11", "page-l0123456789abcdef"]);
    const preview = screen.getByTitle("Preview");
    expect(preview).toHaveAttribute("src", "/api/pages/12");
    expect(preview).toHaveAttribute("sandbox", "allow-scripts");
  });

  it("S5: a page can be previewed, answered, opened in full, and leads to its session", async () => {
    const user = await openPages();
    await user.click(await screen.findByTestId("page-l0123456789abcdef"));
    expect(screen.getByTitle("Preview")).toHaveAttribute("src", "/api/lavish/0123456789abcdef");
    expect(screen.getByRole("link", { name: "Open Full Page" })).toHaveAttribute("href", "/api/lavish/0123456789abcdef");
    expect(screen.queryByRole("link", { name: "Answer" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Go to Session" })).toBeNull();

    await user.click(screen.getByTestId("page-p11"));
    expect(screen.getByRole("link", { name: "Answer" })).toHaveAttribute("href", ANSWER);
    await user.click(screen.getByRole("button", { name: "Go to Session" }));
    expect(within(await screen.findByTestId("detail")).getByRole("heading", { name: "Fix login" })).toBeInTheDocument();
  });

  it("S5: the filter and the search narrow the list", async () => {
    const user = await openPages();
    await screen.findByTestId("page-p12");
    const filter = screen.getByRole("group", { name: "Page type" });
    await user.click(within(filter).getByRole("button", { name: "Plans" }));
    expect(shownRows()).toEqual(["page-p11"]);
    expect(screen.getByTitle("Preview")).toHaveAttribute("src", "/api/pages/11");
    await user.click(within(filter).getByRole("button", { name: "Verdicts" }));
    expect(shownRows()).toEqual(["page-p12"]);
    await user.click(within(filter).getByRole("button", { name: "All" }));
    await user.type(screen.getByRole("searchbox", { name: "Search pages" }), "LOOSE");
    expect(shownRows()).toEqual(["page-l0123456789abcdef"]);
    await user.type(screen.getByRole("searchbox", { name: "Search pages" }), "zzz");
    expect(shownRows()).toEqual([]);
    expect(screen.queryByTitle("Preview")).toBeNull();
  });

  it("S5: a list that cannot load says so", async () => {
    pages = null;
    await openPages();
    expect(await screen.findByRole("alert")).toBeInTheDocument();
  });
});
