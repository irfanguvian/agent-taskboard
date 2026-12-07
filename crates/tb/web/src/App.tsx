import { useEffect, useRef, useState } from "react";
import Board from "./Board";
import Detail from "./Detail";
import GroupRail from "./GroupRail";
import History from "./History";
import NewSessionSheet from "./NewSessionSheet";
import { Icon } from "./icons";
import { Group, Job, Session, Status, getJson, startFirstMate, withGroup } from "./api";

type Tab = "board" | "history";

function getDocumentTitle(waiting: number): string {
  return waiting > 0 ? `(${waiting}) Taskboard` : "Taskboard";
}

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [groups, setGroups] = useState<Group[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [historySessions, setHistorySessions] = useState<Session[]>([]);
  const [selectedGroupId, setSelectedGroupId] = useState<number | null>(null);
  const [selectedSessionId, setSelectedSessionId] = useState<number | null>(null);
  const [tab, setTab] = useState<Tab>("board");
  const [isCreating, setIsCreating] = useState(false);
  const [refreshCount, setRefreshCount] = useState(0);
  const [loadFailure, setLoadFailure] = useState<string | null>(null);
  const newSessionButton = useRef<HTMLButtonElement>(null);

  function refresh() {
    setRefreshCount((count) => count + 1);
  }

  useEffect(() => {
    let isStale = false;
    async function loadBoard() {
      try {
        const [nextStatus, nextSessions, nextGroups, nextJobs] = await Promise.all([
          getJson<Status>("/api/status"),
          getJson<Session[]>(withGroup("/api/sessions", selectedGroupId)),
          getJson<Group[]>("/api/groups"),
          getJson<Job[]>("/api/jobs"),
        ]);
        if (isStale) return;
        setStatus(nextStatus);
        setSessions(nextSessions);
        setGroups(nextGroups);
        setJobs(nextJobs);
        setLoadFailure(null);
      } catch (error) {
        if (!isStale) setLoadFailure(error instanceof Error ? error.message : "Could not load the board");
      }
    }
    loadBoard();
    return () => {
      isStale = true;
    };
  }, [selectedGroupId, refreshCount]);

  useEffect(() => {
    if (tab !== "history") return;
    let isStale = false;
    getJson<Session[]>(withGroup("/api/history", selectedGroupId))
      .then((nextHistory) => {
        if (!isStale) setHistorySessions(nextHistory);
      })
      .catch((error) => {
        if (!isStale) setLoadFailure(error instanceof Error ? error.message : "Could not load the history");
      });
    return () => {
      isStale = true;
    };
  }, [tab, selectedGroupId, refreshCount]);

  useEffect(() => {
    const events = new EventSource("/api/events");
    let hasOpened = false;
    events.addEventListener("changed", refresh);
    events.addEventListener("open", () => {
      if (hasOpened) refresh();
      hasOpened = true;
    });
    return () => events.close();
  }, []);

  useEffect(() => {
    document.title = getDocumentTitle(status?.waiting ?? 0);
  }, [status?.waiting]);

  function closeNewSession() {
    setIsCreating(false);
    newSessionButton.current?.focus();
  }

  async function openFirstMate() {
    const mate = await startFirstMate();
    if (typeof mate === "string") {
      setLoadFailure(mate);
      return;
    }
    setTab("board");
    setSelectedGroupId(null);
    setSelectedSessionId(mate.id);
    refresh();
  }

  function handleCreated() {
    closeNewSession();
    refresh();
  }

  const selectedSession = sessions.find((session) => session.id === selectedSessionId);
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const isRamLow = status !== null && status.ram_free_percent < status.min_free_percent;

  return (
    <div className="shell">
      <GroupRail groups={groups} selectedGroupId={selectedGroupId} onSelect={setSelectedGroupId} onChanged={refresh} />
      <main className="main">
        <header className="toolbar">
          <h1 className="t-large-title tb-title">{tab === "board" ? "Board" : "History"}</h1>
          {status && (
            <ul className="stats" aria-label="Capacity">
              <li className={`pill ${isRamLow ? "hue-rose" : "hue-gray"}`}>RAM free {status.ram_free_percent}%</li>
              <li className="pill hue-gray">
                Running {status.running}/{status.max_running}
              </li>
              <li className="pill hue-gray">Queue {status.queued}</li>
            </ul>
          )}
          <div className="seg" role="tablist" aria-label="View">
            <button
              type="button"
              role="tab"
              data-testid="tab-board"
              aria-selected={tab === "board"}
              onClick={() => setTab("board")}
            >
              Board
            </button>
            <button
              type="button"
              role="tab"
              data-testid="tab-history"
              aria-selected={tab === "history"}
              onClick={() => setTab("history")}
            >
              History
            </button>
          </div>
          <button type="button" className="btn btn-gray" onClick={openFirstMate}>
            First mate
          </button>
          <button type="button" className="btn" ref={newSessionButton} onClick={() => setIsCreating(true)}>
            <Icon name="plus" />
            New session
          </button>
        </header>

        <div className="page">
          {loadFailure !== null && (
            <p className="err" role="alert">
              {loadFailure}
            </p>
          )}
          {tab === "board" ? (
            <>
              <Board
                sessions={sessions}
                groups={groups}
                jobs={jobs}
                selectedSessionId={selectedSessionId}
                onSelect={setSelectedSessionId}
              />
              {selectedSession && (
                <Detail
                  session={selectedSession}
                  groupName={groupNames.get(selectedSession.group_id) ?? ""}
                  onChanged={refresh}
                />
              )}
            </>
          ) : (
            <History sessions={historySessions} groups={groups} />
          )}
        </div>
      </main>
      {isCreating && (
        <NewSessionSheet
          folders={groups.flatMap((group) => group.folders)}
          onClose={closeNewSession}
          onCreated={handleCreated}
        />
      )}
    </div>
  );
}
