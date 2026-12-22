import { cleanup, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import Board from "./Board";
import { Group, Session, Status } from "./api";

function status(free: number): Status {
  return {
    running: 1,
    queued: 1,
    waiting: 0,
    ram_free_percent: free,
    max_running: null,
    min_free_percent: 12,
    queue_needs_percent: 29,
    sessions_ram_mb: 0,
    ram_estimate_mb: 1374,
  };
}

function showCard(free: number, extra: Partial<Session>) {
  const session = {
    id: 30,
    title: "V2.3 tickets",
    group_id: 1,
    job_id: null,
    phase: "backlog",
    queued: true,
    stopped: false,
    waiting: false,
    state: null,
    error: null,
    ram_mb: null,
    ram_estimate_mb: null,
    eta: null,
    activity: null,
    background: [],
    resumed_by_hand: false,
    ...extra,
  } as unknown as Session;
  render(
    <Board
      sessions={[session]}
      groups={[{ id: 1, name: "harbor" } as Group]}
      jobs={[]}
      status={status(free)}
      queuePositions={new Map([[30, 1]])}
      sessionsById={new Map()}
      onSelect={() => {}}
      onOpenSession={() => {}}
      onResume={async () => {}}
    />,
  );
  return screen.getByTestId("card-30").textContent;
}

it("shows the ticket number and why a new ticket waits", () => {
  const text = showCard(20, {});
  expect(text).toContain("#30");
  expect(text).toContain("waits for RAM: needs 29%, free 20%");
});

it("asks only for the floor when the ticket was resumed by hand", () => {
  expect(showCard(9, { resumed_by_hand: true })).toContain("waits for RAM: needs 12%, free 9%");
});

it("says a resumed ticket starts soon when only the minute between starts holds it", () => {
  const text = showCard(20, { resumed_by_hand: true });
  expect(text).toContain("starts soon, one per minute");
  expect(text).not.toContain("waits for RAM");
});

it("gives no RAM reason when RAM is enough, the ticket runs, or its start failed", () => {
  expect(showCard(29, {})).not.toContain("waits for RAM");
  cleanup();
  expect(showCard(5, { phase: "working", queued: false })).not.toContain("waits for RAM");
  cleanup();
  expect(showCard(5, { error: "herdr failed" })).not.toContain("waits for RAM");
});
