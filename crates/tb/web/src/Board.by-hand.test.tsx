import { expect, it } from "vitest";
import type { Session, Status } from "./api";
import { getQueueReason } from "./Board";

const ticket = (isMine: boolean) =>
  ({ id: 30, queued: true, stopped: false, error: null, resumed_by_hand: false, made_by_hand: isMine }) as unknown as Session;

const ramAt = (free: number) => ({ ram_free_percent: free, min_free_percent: 12, queue_needs_percent: 19 }) as unknown as Status;

it("W7: a ticket he made waits for 12% free RAM, one from a session for 19%", () => {
  expect(getQueueReason(ticket(true), ramAt(9))).toBe("waits for RAM: needs 12%, free 9%");
  expect(getQueueReason(ticket(false), ramAt(18))).toBe("waits for RAM: needs 19%, free 18%");
});

it("W7: with 18% free it says that the ticket starts soon", () => {
  expect(getQueueReason(ticket(true), ramAt(18))).toBe("starts soon, one per minute");
});
