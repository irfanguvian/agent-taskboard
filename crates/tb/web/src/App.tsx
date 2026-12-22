import { useEffect, useRef, useState } from "react";
import Board from "./Board";
import Detail from "./Detail";
import GroupsDialog from "./GroupsDialog";
import HerdrPanes from "./HerdrPanes";
import History from "./History";
import MatePopup from "./MatePopup";
import NeedsYou from "./NeedsYou";
import NewSheet from "./NewSheet";
import Pages from "./Pages";
import Reminders from "./Reminders";
import Toolbar, { Tab } from "./Toolbar";
import {
  FirstMateInfo,
  Group,
  HerdrPane,
  Job,
  PageEntry,
  Reminder,
  Session,
  Status,
  getJson,
  getQueuePositions,
  sendRequest,
  withGroup,
} from "./api";

type Dialog = "new" | "groups" | null;

type Part = "board" | "mate" | "reminders" | "herdr" | "history" | "pages";

const ALL_PARTS: Part[] = ["board", "mate", "reminders", "herdr", "history", "pages"];

const PARTS_BY_TOPIC = new Map<string, Part[]>([
  ["sessions", ["board", "mate", "history", "pages"]],
  ["groups", ["board", "history", "pages"]],
  ["herdr", ["herdr"]],
  ["reminders", ["reminders"]],
  ["updates", ["mate"]],
]);

const EVENT_WAIT_MS = 100;

function isSessionInGroup(session: Session, groupId: number): boolean {
  return session.group_id === groupId || (session.workers ?? []).some((worker) => worker.group_id === groupId);
}

function isPaneInGroup(pane: HerdrPane, group: Group | null): boolean {
  if (group === null) return false;
  return group.folders.some((folder) => {
    const name = folder.split("/").filter(Boolean).pop();
    return (
      pane.cwd === folder ||
      pane.cwd.startsWith(`${folder}/`) ||
      (name !== undefined && pane.cwd.includes(`/.herdr/worktrees/${name}/`))
    );
  });
}

function getPartsOfTopic(topic: unknown): Part[] {
  return (typeof topic === "string" ? PARTS_BY_TOPIC.get(topic) : undefined) ?? ALL_PARTS;
}

function getDocumentTitle(waiting: number): string {
  return waiting > 0 ? `(${waiting}) Taskboard` : "Taskboard";
}

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [groups, setGroups] = useState<Group[]>([]);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [historySessions, setHistorySessions] = useState<Session[]>([]);
  const [pages, setPages] = useState<PageEntry[] | null>(null);
  const [pagesFailure, setPagesFailure] = useState<string | null>(null);
  const [firstMate, setFirstMate] = useState<FirstMateInfo | null>(null);
  const [reminders, setReminders] = useState<Reminder[] | null>([]);
  const [herdrPanes, setHerdrPanes] = useState<HerdrPane[]>([]);
  const [selectedGroupId, setSelectedGroupId] = useState<number | null>(null);
  const [openedSession, setOpenedSession] = useState<Session | null>(null);
  const [tab, setTab] = useState<Tab>("board");
  const [dialog, setDialog] = useState<Dialog>(null);
  const [loadFailure, setLoadFailure] = useState<string | null>(null);
  const [updatesVersion, setUpdatesVersion] = useState(0);
  const latestOpen = useRef(0);

  const isMounted = useRef(true);
  const latestLoads = useRef<Record<Part, number>>({ board: 0, mate: 0, reminders: 0, herdr: 0, history: 0, pages: 0 });
  const shown = useRef({ tab, selectedGroupId, openedSessionId: openedSession?.id ?? null });
  shown.current = { tab, selectedGroupId, openedSessionId: openedSession?.id ?? null };

  function startLoad(part: Part): number {
    latestLoads.current[part] += 1;
    return latestLoads.current[part];
  }

  function isLatestLoad(part: Part, load: number): boolean {
    return isMounted.current && latestLoads.current[part] === load;
  }

  async function loadOpenedSession(liveSessions: Session[], boardLoad: number) {
    const openedSessionId = shown.current.openedSessionId;
    if (openedSessionId === null || liveSessions.some((session) => session.id === openedSessionId)) return;
    const fresh = await getJson<Session>(`/api/sessions/${openedSessionId}`).catch(() => null);
    if (fresh === null || fresh.id !== openedSessionId) return;
    if (isLatestLoad("board", boardLoad) && shown.current.openedSessionId === openedSessionId) setOpenedSession(fresh);
  }

  async function loadBoard() {
    const load = startLoad("board");
    try {
      const [nextStatus, nextSessions, nextGroups, nextJobs] = await Promise.all([
        getJson<Status>("/api/status"),
        getJson<Session[]>("/api/sessions?live=1"),
        getJson<Group[]>("/api/groups"),
        getJson<Job[]>("/api/jobs?live=1"),
      ]);
      if (!isLatestLoad("board", load)) return;
      setStatus(nextStatus);
      setSessions(nextSessions);
      setGroups(nextGroups);
      setJobs(nextJobs);
      setLoadFailure(null);
      await loadOpenedSession(nextSessions, load);
    } catch (error) {
      if (isLatestLoad("board", load)) setLoadFailure(error instanceof Error ? error.message : "Could not load the board");
    }
  }

  function loadFirstMate() {
    const load = startLoad("mate");
    getJson<FirstMateInfo>("/api/firstmate")
      .then((next) => isLatestLoad("mate", load) && setFirstMate(next))
      .catch(() => isLatestLoad("mate", load) && setFirstMate(null));
  }

  function loadReminders() {
    const load = startLoad("reminders");
    getJson<Reminder[]>("/api/reminders")
      .then((next) => isLatestLoad("reminders", load) && setReminders(next))
      .catch(() => isLatestLoad("reminders", load) && setReminders(null));
  }

  function loadHerdrPanes() {
    const load = startLoad("herdr");
    getJson<HerdrPane[]>("/api/herdr")
      .then((next) => isLatestLoad("herdr", load) && setHerdrPanes(next))
      .catch(() => isLatestLoad("herdr", load) && setHerdrPanes([]));
  }

  function loadHistory() {
    const load = startLoad("history");
    if (shown.current.tab !== "history") return;
    getJson<Session[]>(withGroup("/api/history", shown.current.selectedGroupId))
      .then((nextHistory) => {
        if (isLatestLoad("history", load)) setHistorySessions(nextHistory);
      })
      .catch((error) => {
        if (isLatestLoad("history", load)) setLoadFailure(error instanceof Error ? error.message : "Could not load the history");
      });
  }

  function loadPages() {
    const load = startLoad("pages");
    if (shown.current.tab !== "pages") return;
    getJson<PageEntry[]>("/api/pages")
      .then((nextPages) => {
        if (!isLatestLoad("pages", load)) return;
        setPages(nextPages);
        setPagesFailure(null);
      })
      .catch((error) => {
        if (isLatestLoad("pages", load)) setPagesFailure(error instanceof Error ? error.message : "Could not load the pages");
      });
  }

  function loadParts(parts: Iterable<Part>) {
    const loaders: Record<Part, () => void> = {
      board: loadBoard,
      mate: loadFirstMate,
      reminders: loadReminders,
      herdr: loadHerdrPanes,
      history: loadHistory,
      pages: loadPages,
    };
    for (const part of new Set(parts)) loaders[part]();
  }

  function refresh() {
    loadParts(ALL_PARTS);
  }

  useEffect(() => {
    isMounted.current = true;
    refresh();
    return () => {
      isMounted.current = false;
    };
  }, []);

  useEffect(() => {
    loadHistory();
  }, [tab, selectedGroupId]);

  useEffect(() => {
    loadPages();
  }, [tab]);

  useEffect(() => {
    const events = new EventSource("/api/events");
    const waitingParts = new Set<Part>();
    let waitTimer: ReturnType<typeof setTimeout> | null = null;
    let hasOpened = false;
    function loadWaitingParts() {
      waitTimer = null;
      const parts = [...waitingParts];
      waitingParts.clear();
      loadParts(parts);
    }
    events.addEventListener("changed", (event: MessageEvent) => {
      if (event.data === "updates" || !PARTS_BY_TOPIC.has(event.data)) setUpdatesVersion((version) => version + 1);
      for (const part of getPartsOfTopic(event.data)) waitingParts.add(part);
      if (waitTimer === null) waitTimer = setTimeout(loadWaitingParts, EVENT_WAIT_MS);
    });
    events.addEventListener("open", () => {
      if (hasOpened) refresh();
      hasOpened = true;
    });
    return () => {
      if (waitTimer !== null) clearTimeout(waitTimer);
      events.close();
    };
  }, []);

  useEffect(() => {
    document.title = getDocumentTitle(status?.waiting ?? 0);
  }, [status?.waiting]);

  function openSession(session: Session | null) {
    latestOpen.current += 1;
    setOpenedSession(session);
  }

  async function openCard(session: Session) {
    const open = (latestOpen.current += 1);
    if (session.orchestrator && session.stopped && !session.paused && session.phase !== "done") {
      const error = await sendRequest(`/api/sessions/${session.id}/resume`, "POST");
      if (error !== null) setLoadFailure(error);
      refresh();
    }
    if (isMounted.current && latestOpen.current === open) setOpenedSession(session);
  }

  async function resumePausedSession(id: number) {
    const error = await sendRequest(`/api/sessions/${id}/resume`, "POST");
    if (error === null) {
      refresh();
      return;
    }
    await loadBoard();
    setLoadFailure(error);
  }

  async function openSessionById(id: number) {
    const known = sessions.find((session) => session.id === id);
    if (known) {
      openSession(known);
      return;
    }
    const open = (latestOpen.current += 1);
    const fresh = await getJson<Session>(`/api/sessions/${id}`).catch(() => null);
    if (fresh !== null && isMounted.current && latestOpen.current === open) setOpenedSession(fresh);
  }

  function handleCreated() {
    setDialog(null);
    refresh();
  }

  function handleGroupGone(groupId: number) {
    if (selectedGroupId === groupId) setSelectedGroupId(null);
    refresh();
  }

  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const filterGroups = groups.filter((group) => (group.mate_sessions ?? 0) === 0 || (group.task_sessions ?? 0) > 0);
  const sessionsById = new Map(sessions.map((session) => [session.id, session]));
  const selectedGroup = groups.find((group) => group.id === selectedGroupId) ?? null;
  const visibleSessions = sessions.filter(
    (session) =>
      (!session.parent || !sessionsById.has(session.parent.id)) &&
      (selectedGroupId === null || isSessionInGroup(session, selectedGroupId)),
  );
  const visibleHerdrPanes =
    selectedGroupId === null ? herdrPanes : herdrPanes.filter((pane) => isPaneInGroup(pane, selectedGroup));
  const shownSession =
    openedSession === null ? null : (sessions.find((session) => session.id === openedSession.id) ?? openedSession);
  const waitingSessions = sessions.filter(
    (session) => session.waiting && (selectedGroupId === null || session.group_id === selectedGroupId),
  );
  const visiblePages = selectedGroup === null ? pages : (pages?.filter((page) => page.group === selectedGroup.name) ?? null);
  const mateUpdates = firstMate?.updates ?? [];

  return (
    <div className="shell">
      <Toolbar
        status={status}
        groups={filterGroups}
        selectedGroupId={selectedGroupId}
        tab={tab}
        onSelectGroup={setSelectedGroupId}
        onSelectTab={setTab}
        onEditGroups={() => setDialog("groups")}
        onNew={() => setDialog("new")}
      />

      <main className="page">
        {loadFailure !== null && (
          <p className="err" role="alert">
            {loadFailure}
          </p>
        )}
        {tab === "board" && waitingSessions.length > 0 && (
          <NeedsYou sessions={waitingSessions} groupNames={groupNames} onOpenSession={openSessionById} />
        )}
        {tab === "board" && (
          <Board
            sessions={visibleSessions}
            groups={groups}
            jobs={jobs}
            status={status}
            queuePositions={getQueuePositions(sessions)}
            sessionsById={sessionsById}
            onSelect={openCard}
            onOpenSession={openSessionById}
            onResume={resumePausedSession}
          />
        )}
        {tab === "board" && visibleHerdrPanes.length > 0 && <HerdrPanes panes={visibleHerdrPanes} />}
        {tab === "pages" && <Pages pages={visiblePages} failure={pagesFailure} onOpenSession={openSessionById} />}
        {tab === "reminders" && <Reminders reminders={reminders} onChanged={refresh} />}
        {tab === "history" && <History sessions={historySessions} groups={groups} onOpen={openSession} onChanged={refresh} />}
      </main>

      <MatePopup firstMate={firstMate} onSent={loadFirstMate} />

      {shownSession && (
        <Detail
          session={shownSession}
          sessionsById={sessionsById}
          groupName={groupNames.get(shownSession.group_id) ?? ""}
          mateUpdates={mateUpdates}
          updatesVersion={updatesVersion}
          onOpenSession={openSessionById}
          onChanged={refresh}
          onClose={() => openSession(null)}
        />
      )}
      {dialog === "new" && (
        <NewSheet onClose={() => setDialog(null)} onCreated={handleCreated} />
      )}
      {dialog === "groups" && (
        <GroupsDialog
          groups={groups}
          onChanged={refresh}
          onGone={handleGroupGone}
          onClose={() => setDialog(null)}
        />
      )}
    </div>
  );
}
