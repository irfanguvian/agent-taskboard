import { describe, expect, it } from "vitest";
import { getActivityLine, getStatusPill } from "./Board";
import type { Session } from "./api";

const now = 2_000_000;

function card(extra: Partial<Session>): Session {
  return {
    queued: false,
    stopped: false,
    waiting: false,
    waiting_source: null,
    state: "idle",
    activity: null,
    background: [],
    ...extra,
  } as Session;
}

describe("card activity line", () => {
  it("a background shell shows Working and its name with how long it runs", () => {
    const session = card({ state: "working", background: [{ label: "fetch.sh 7", since: now - 26 * 60 }] });
    expect(getStatusPill(session, undefined)).toEqual({ label: "Working", hue: "hue-mint" });
    expect(getActivityLine(session, now)).toBe("background: fetch.sh 7 · 26m");
  });

  it("two shells name the first and count the rest", () => {
    const session = card({
      state: "working",
      background: [
        { label: "fetch.sh 7", since: now - 90 * 60 },
        { label: "npm test", since: now - 30 },
      ],
    });
    expect(getActivityLine(session, now)).toBe("background: fetch.sh 7 · 1h 30m +1");
  });

  it("mid-turn shows the last step", () => {
    const session = card({ state: "working", activity: { text: "Bash: Run the web tests", at: now - 5 } });
    expect(getActivityLine(session, now)).toBe("Bash: Run the web tests");
  });

  it("a page wait says what it waits on", () => {
    const session = card({ waiting: true, waiting_source: "page", activity: { text: "Bash: x", at: now } });
    expect(getActivityLine(session, now)).toBe("waiting on you: plan page");
  });

  it("nothing known shows no line", () => {
    expect(getActivityLine(card({}), now)).toBeNull();
    expect(getActivityLine(card({ queued: true, activity: { text: "Bash: x", at: now } }), now)).toBeNull();
  });
});
