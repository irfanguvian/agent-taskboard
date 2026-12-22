import { useEffect, useState } from "react";
import { WAITING_ON } from "./Board";
import { MateUpdate, PHASE_LABELS, Phase, Session, TimelineEntry, formatClock, getJson } from "./api";

const SENTENCES: Record<string, string> = {
  created: "Ticket filed",
  started: "Started",
  restarted: "Restarted",
  answered: "You answered",
  stopped: "Stopped",
  resumed: "Resumed",
  reopened: "Back from History",
  linked: "Opened in herdr",
  done: "Done",
};

function getSentence(entry: TimelineEntry): string {
  const detail = entry.detail ?? "";
  if (entry.kind === "phase") return `${detail === "final" ? "Reached" : "Moved to"} ${PHASE_LABELS[detail as Phase] ?? detail}`;
  if (entry.kind === "waiting") return `Needs you: ${WAITING_ON[detail] ?? "your reply"}`;
  if (entry.kind === "paused") return detail === "" ? "Paused" : `Paused: waiting for ${detail}`;
  if (entry.kind === "error") return `Error: ${detail}`;
  return SENTENCES[entry.kind] ?? entry.kind;
}

interface WhatHappenedProps {
  session: Session;
  updates: MateUpdate[];
  updatesVersion: number;
}

interface Story {
  sessionId: number;
  entries: TimelineEntry[];
}

export default function WhatHappened({ session, updates, updatesVersion }: WhatHappenedProps) {
  const [story, setStory] = useState<Story | null>(null);
  const [isFailed, setIsFailed] = useState(false);

  useEffect(() => {
    let isCurrent = true;
    getJson<TimelineEntry[]>(`/api/sessions/${session.id}/timeline`)
      .then((entries) => {
        if (!isCurrent) return;
        setStory({ sessionId: session.id, entries });
        setIsFailed(false);
      })
      .catch(() => isCurrent && setIsFailed(true));
    return () => {
      isCurrent = false;
    };
  }, [session, updatesVersion]);

  const entries = story?.sessionId === session.id ? story.entries : [];
  const lines = [
    ...entries.map((entry) => ({
      at: entry.at,
      title: entry.session?.title ?? null,
      text: getSentence(entry),
      hue: entry.kind === "waiting" ? "hue-peach" : entry.detail === "final" ? "hue-mint" : "hue-gray",
    })),
    ...updates.map((update) => ({ at: update.at, title: null, text: update.text, hue: "hue-lavender" })),
  ].sort((first, second) => second.at - first.at);

  return (
    <section className="story" aria-label="What Happened">
      <h3 className="t-headline">What Happened</h3>
      {lines.length === 0 ? (
        <p className="t-footnote subtle">{isFailed ? "Could not load what happened." : "Nothing yet."}</p>
      ) : (
        <ol className="story-lines">
          {lines.map((line, index) => (
            <li key={`${line.at}-${index}`}>
              <span className="t-footnote subtle num">{formatClock(line.at)}</span>
              <span className={`dot ${line.hue}`} />
              <span className="story-text">
                {line.title && <span className="muted">{line.title}: </span>}
                <span>{line.text}</span>
              </span>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
