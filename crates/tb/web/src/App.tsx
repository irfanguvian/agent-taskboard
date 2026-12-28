import { useEffect, useRef, useState } from "react";
import Board from "./Board";
import { PressAnswer } from "./ButtonCards";
import ButtonSheet from "./ButtonSheet";
import Detail from "./Detail";
import History from "./History";
import Home from "./Home";
import ModelSheet from "./ModelSheet";
import NeedsYou from "./NeedsYou";
import NewSheet from "./NewSheet";
import Pages from "./Pages";
import Projects from "./Projects";
import PromptAudit from "./PromptAudit";
import RunSheet, { PaneSheet, RunView } from "./RunSheet";
import Side, { SCREENS, Screen } from "./Side";
import Toolbar from "./Toolbar";
import { warmTerminal } from "./WarmTerminal";
import {
  Audit,
  FirstMateInfo,
  Group,
  HerdrPane,
  Job,
  ModelSettings,
  PageEntry,
  Project,
  Reminder,
  STEPS,
  Session,
  Status,
  TaskButton,
  getJson,
  getQueuePositions,
  sendRequest,
} from "./api";
import { switchToNewBuild } from "./newBuild";
import { getColumn, getFirstView, isNeedingYou, isPaneNeedingYou, isRunRunning, isTicketRunning } from "./runs";
import useKeys from "./useKeys";
import useSendBox from "./useSendBox";

declare global {
  interface Window {
    webkit?: { messageHandlers?: { badge?: { postMessage: (count: number) => void } } };
  }
}

type Dialog = "new" | "button" | "model" | null;

const ALL_PARTS = ["board", "mate", "reminders", "herdr", "history", "pages", "projects", "buttons", "audit", "settings"] as const;

type Part = (typeof ALL_PARTS)[number] | "status";

const PARTS_BY_TOPIC = new Map<string, readonly Part[]>([
  ["sessions", ["board", "mate", "history", "pages"]],
  ["groups", ["board", "history", "pages"]],
  ["herdr", ["herdr"]],
  ["reminders", ["reminders"]],
  ["updates", ["mate"]],
  ["projects", ["projects"]],
  ["buttons", ["buttons"]],
  ["audit", ["audit"]],
  ["ram", ["status"]],
  ["settings", ["settings"]],
  ["files", []],
]);

const EVENT_WAIT_MS = 100;
const TOAST_MS = 2200;
const APP_NAME = "agent-taskboard";

function hasProjectList(screen: Screen): boolean {
  return screen === "home" || screen === "projects";
}

function getPartsOfTopic(topic: unknown): readonly Part[] {
  return (typeof topic === "string" ? PARTS_BY_TOPIC.get(topic) : undefined) ?? ALL_PARTS;
}

function getScreenOfAddress(): Screen {
  return SCREENS.find((screen) => `#${screen}` === location.hash) ?? "home";
}

function getDocumentTitle(needsCount: number): string {
  return needsCount > 0 ? `(${needsCount}) ${APP_NAME}` : APP_NAME;
}

function isOnBoard(work: Session | HerdrPane): boolean {
  const column = getColumn(work);
  return STEPS.some((step) => step === column);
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
  const [projects, setProjects] = useState<Project[] | null>(null);
  const [isProjectsFailed, setIsProjectsFailed] = useState(false);
  const [buttons, setButtons] = useState<TaskButton[] | null>(null);
  const [isButtonsFailed, setIsButtonsFailed] = useState(false);
  const [audit, setAudit] = useState<Audit | null>(null);
  const [isAuditFailed, setIsAuditFailed] = useState(false);
  const [settings, setSettings] = useState<ModelSettings | null>(null);
  const [openedSession, setOpenedSession] = useState<Session | null>(null);
  const [openedView, setOpenedView] = useState<RunView>("terminal");
  const [openedPane, setOpenedPane] = useState<HerdrPane | null>(null);
  const [editedButton, setEditedButton] = useState<TaskButton | null>(null);
  const [screen, setScreen] = useState<Screen>(getScreenOfAddress);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [toast, setToast] = useState<{ text: string } | null>(null);
  const [loadFailure, setLoadFailure] = useState<string | null>(null);
  const [updatesVersion, setUpdatesVersion] = useState(0);
  const [filesVersion, setFilesVersion] = useState(0);
  const latestOpen = useRef(0);

  const isMounted = useRef(true);
  const latestLoads = useRef(new Map<Part, number>());
  const shown = useRef({ screen, openedSessionId: openedSession?.id ?? null });
  shown.current = { screen, openedSessionId: openedSession?.id ?? null };
  const box = useSendBox({ projects, sessions, onChanged: refresh, onToast: showToast });

  function startLoad(part: Part): number {
    const load = (latestLoads.current.get(part) ?? 0) + 1;
    latestLoads.current.set(part, load);
    return load;
  }

  function isLatestLoad(part: Part, load: number): boolean {
    return isMounted.current && latestLoads.current.get(part) === load;
  }

  async function loadOpenedSession(liveSessions: Session[], boardLoad: number) {
    const openedSessionId = shown.current.openedSessionId;
    if (openedSessionId === null || liveSessions.some((session) => session.id === openedSessionId)) return;
    const fresh = await getJson<Session>(`/api/sessions/${openedSessionId}`).catch(() => null);
    if (fresh === null || fresh.id !== openedSessionId) return;
    if (isLatestLoad("board", boardLoad) && shown.current.openedSessionId === openedSessionId) setOpenedSession(fresh);
  }

  function loadStatus() {
    const load = startLoad("status");
    getJson<Status>("/api/status")
      .then((next) => isLatestLoad("status", load) && setStatus((current) => (current === null ? null : next)))
      .catch(() => undefined);
  }

  async function loadBoard() {
    const load = startLoad("board");
    const statusLoad = startLoad("status");
    try {
      const [nextStatus, nextSessions, nextGroups, nextJobs] = await Promise.all([
        getJson<Status>("/api/status"),
        getJson<Session[]>("/api/sessions?live=1"),
        getJson<Group[]>("/api/groups"),
        getJson<Job[]>("/api/jobs?live=1"),
      ]);
      if (!isLatestLoad("board", load)) return;
      setStatus((current) => (current === null || isLatestLoad("status", statusLoad) ? nextStatus : current));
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
      .then((next) => {
        if (!isLatestLoad("herdr", load)) return;
        setHerdrPanes(next);
        setOpenedPane((current) => next.find((pane) => pane.pane === current?.pane) ?? null);
      })
      .catch(() => isLatestLoad("herdr", load) && setHerdrPanes([]));
  }

  function loadHistory() {
    const load = startLoad("history");
    if (shown.current.screen !== "history") return;
    getJson<Session[]>("/api/history")
      .then((nextHistory) => {
        if (isLatestLoad("history", load)) setHistorySessions(nextHistory);
      })
      .catch((error) => {
        if (isLatestLoad("history", load)) setLoadFailure(error instanceof Error ? error.message : "Could not load the history");
      });
  }

  function loadPages() {
    const load = startLoad("pages");
    if (shown.current.screen !== "pages") return;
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

  function loadProjects() {
    const load = startLoad("projects");
    getJson<Project[]>("/api/projects")
      .then((next) => {
        if (!isLatestLoad("projects", load)) return;
        setProjects(next);
        setIsProjectsFailed(false);
      })
      .catch(() => isLatestLoad("projects", load) && setIsProjectsFailed(true));
  }

  function loadButtons() {
    const load = startLoad("buttons");
    getJson<TaskButton[]>("/api/buttons")
      .then((next) => {
        if (!isLatestLoad("buttons", load)) return;
        setButtons(next);
        setIsButtonsFailed(false);
      })
      .catch(() => isLatestLoad("buttons", load) && setIsButtonsFailed(true));
  }

  function loadAudit() {
    const load = startLoad("audit");
    getJson<Audit>("/api/audit")
      .then((next) => {
        if (!isLatestLoad("audit", load)) return;
        setAudit(next.places ? next : null);
        setIsAuditFailed(!next.places);
      })
      .catch(() => isLatestLoad("audit", load) && setIsAuditFailed(true));
  }

  function loadSettings() {
    const load = startLoad("settings");
    getJson<ModelSettings>("/api/settings")
      .then((next) => isLatestLoad("settings", load) && setSettings(next.model ? next : null))
      .catch(() => undefined);
  }

  function loadParts(parts: Iterable<Part>) {
    const loaders: Record<Part, () => void> = {
      board: loadBoard,
      status: loadStatus,
      mate: loadFirstMate,
      reminders: loadReminders,
      herdr: loadHerdrPanes,
      history: loadHistory,
      pages: loadPages,
      projects: loadProjects,
      buttons: loadButtons,
      audit: loadAudit,
      settings: loadSettings,
    };
    for (const part of new Set(parts)) loaders[part]();
  }

  function refresh() {
    loadParts(ALL_PARTS);
  }

  useEffect(() => {
    isMounted.current = true;
    refresh();
    warmTerminal();
    return () => {
      isMounted.current = false;
    };
  }, []);

  useEffect(() => {
    loadHistory();
  }, [screen]);

  useEffect(() => {
    loadPages();
  }, [screen]);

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
      if (event.data === "files" || !PARTS_BY_TOPIC.has(event.data)) setFilesVersion((version) => version + 1);
      for (const part of getPartsOfTopic(event.data)) waitingParts.add(part);
      if (waitTimer === null) waitTimer = setTimeout(loadWaitingParts, EVENT_WAIT_MS);
    });
    events.addEventListener("open", () => {
      if (hasOpened) {
        refresh();
        setFilesVersion((version) => version + 1);
        switchToNewBuild(() => window.location.reload());
      }
      hasOpened = true;
    });
    return () => {
      if (waitTimer !== null) clearTimeout(waitTimer);
      events.close();
    };
  }, []);

  useEffect(() => {
    if (toast === null) return;
    const timer = setTimeout(() => setToast(null), TOAST_MS);
    return () => clearTimeout(timer);
  }, [toast]);

  function showToast(text: string) {
    setToast({ text });
  }

  function selectScreen(nextScreen: Screen) {
    history.replaceState(null, "", `#${nextScreen}`);
    setScreen(nextScreen);
    if (hasProjectList(nextScreen) && !hasProjectList(screen)) loadProjects();
  }

  function goToCommand() {
    selectScreen("home");
    box.askFocus();
  }

  function runInProject(projectId: number) {
    box.pickProject(projectId);
    goToCommand();
  }

  function openSession(session: Session | null, view?: RunView) {
    latestOpen.current += 1;
    if (session !== null) setOpenedView(view ?? getFirstView(session));
    setOpenedSession(session);
    if (session !== null) setOpenedPane(null);
  }

  function openPane(pane: HerdrPane) {
    openSession(null);
    setOpenedPane(pane);
  }

  function editButton(button: TaskButton | null) {
    setEditedButton(button);
    setDialog("button");
  }

  function finishPress(button: TaskButton, { session, already_running }: PressAnswer) {
    if (already_running) {
      openSession(session);
      showToast(`${button.name} is already running`);
      return;
    }
    const name = projects?.find((project) => project.id === button.project_id)?.name;
    showToast(name ? `Started in ${name}` : `${button.name} Started`);
    refresh();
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

  async function openSessionById(id: number, view?: RunView) {
    const known = sessions.find((session) => session.id === id);
    if (known) {
      openSession(known, view);
      return;
    }
    const open = (latestOpen.current += 1);
    const fresh = await getJson<Session>(`/api/sessions/${id}`).catch(() => null);
    if (fresh !== null && isMounted.current && latestOpen.current === open) openSession(fresh, view);
  }

  function handleCreated() {
    setDialog(null);
    refresh();
  }

  const tickets = sessions.filter((session) => !session.dispatch);
  const runs = sessions.filter((session) => session.dispatch);
  const needs = sessions
    .filter(isNeedingYou)
    .sort((first, second) => (first.waiting_since ?? Infinity) - (second.waiting_since ?? Infinity) || first.id - second.id);
  const groupNames = new Map(groups.map((group) => [group.id, group.name]));
  const sessionsById = new Map(tickets.map((session) => [session.id, session]));
  const visibleSessions = tickets.filter((session) => !session.parent || !sessionsById.has(session.parent.id));
  const waitingSessions = tickets.filter((session) => session.waiting);
  const shownSession =
    openedSession === null ? null : (sessions.find((session) => session.id === openedSession.id) ?? openedSession);
  const isLoaded = status !== null;
  const hasSheet = shownSession !== null || openedPane !== null || dialog !== null;
  const needingPanes = herdrPanes.filter(isPaneNeedingYou);
  const needingWork = [...needs, ...needingPanes];
  const runningWork = [...sessions.filter(isRunRunning), ...visibleSessions.filter(isTicketRunning), ...herdrPanes.filter((pane) => pane.state === "working")];
  const reports = audit?.places.filter((place) => place.result === "needs_yes").length ?? 0;
  const allNeeds = needingWork.length + (reports > 0 ? 1 : 0);
  const needsCount = isLoaded ? allNeeds : null;
  const boardCount = [...visibleSessions, ...runs, ...herdrPanes].filter(isOnBoard).length;

  function openNextNeed() {
    if (dialog !== null) return;
    if (needingWork.length === 0) {
      if (reports > 0) selectScreen("audit");
      else showToast("No agent needs you");
      return;
    }
    const at = needingWork.findIndex((work) => ("pane" in work ? work.pane === openedPane?.pane : work.id === openedSession?.id));
    const next = needingWork[(at + 1) % needingWork.length];
    if ("pane" in next) openPane(next);
    else openSession(next);
  }

  useKeys({
    n: openNextNeed,
    b: () => !hasSheet && selectScreen("board"),
    "/": () => !hasSheet && goToCommand(),
  });

  useEffect(() => {
    if (needsCount === null) return;
    document.title = getDocumentTitle(needsCount);
    window.webkit?.messageHandlers?.badge?.postMessage(needsCount);
  }, [needsCount]);

  return (
    <div className="shell">
      <Side
        screen={screen}
        status={status}
        projects={projects}
        needsCount={allNeeds}
        boardCount={boardCount}
        needs={needingWork}
        runs={runningWork}
        settings={settings}
        onOpenNextNeed={openNextNeed}
        onSelectScreen={selectScreen}
        onSelectProject={runInProject}
        onEditModel={() => setDialog("model")}
      />

      <main className="main" data-full={screen === "board" || screen === "pages"}>
        {screen === "board" && <Toolbar status={status} onNew={() => setDialog("new")} />}
        {loadFailure !== null && (
          <p className="err load-failure" role="alert">
            {loadFailure}
          </p>
        )}
        {screen === "home" && (
          <Home
            box={box}
            hasSheet={hasSheet}
            status={status}
            sessions={sessions}
            tickets={visibleSessions}
            needs={needs}
            panes={herdrPanes}
            reports={reports}
            auditPlaces={audit?.places.length ?? 0}
            projects={projects}
            buttons={buttons}
            isButtonsFailed={isButtonsFailed}
            reminders={reminders}
            groupNames={groupNames}
            onPressed={finishPress}
            onOpenAudit={() => selectScreen("audit")}
            onEditButton={editButton}
            onNewButton={() => editButton(null)}
            onOpenRun={openSession}
            onOpenPane={openPane}
            onOpenSession={openSessionById}
            onChanged={refresh}
            onToast={showToast}
          />
        )}
        {screen === "board" && (
          <div className="scroll">
            {waitingSessions.length > 0 && (
              <NeedsYou sessions={waitingSessions} groupNames={groupNames} onOpenSession={openSessionById} />
            )}
            <Board
              sessions={visibleSessions}
              runs={runs}
              panes={herdrPanes}
              projects={projects}
              groups={groups}
              jobs={jobs}
              status={status}
              queuePositions={getQueuePositions(tickets)}
              sessionsById={sessionsById}
              onSelect={openCard}
              onOpenRun={openSession}
              onOpenPane={openPane}
              onOpenSession={openSessionById}
              onResume={resumePausedSession}
            />
          </div>
        )}
        {screen === "pages" && (
          <Pages pages={pages} failure={pagesFailure} onOpenSession={openSessionById} onChanged={refresh} />
        )}
        {screen === "history" && (
          <History sessions={historySessions} groups={groups} onOpen={openSession} onChanged={refresh} />
        )}
        {screen === "projects" && (
          <Projects
            projects={projects}
            isFailed={isProjectsFailed}
            needs={needingWork}
            runs={runningWork}
            onRunHere={runInProject}
          />
        )}
        {screen === "audit" && (
          <PromptAudit
            audit={audit}
            isFailed={isAuditFailed}
            onOpenRun={(id) => openSessionById(id, "overview")}
            onChanged={refresh}
            onToast={showToast}
          />
        )}
      </main>

      {shownSession !== null && shownSession.dispatch && (
        <RunSheet
          session={shownSession}
          projects={projects}
          isInLine={audit?.places.some((place) => place.session_id === shownSession.id && place.result === "in_line") ?? false}
          firstView={openedView}
          filesVersion={filesVersion}
          onMove={box.moveRun}
          onMoved={(moved) => shown.current.openedSessionId === shownSession.id && openSession(moved)}
          onChanged={refresh}
          onToast={showToast}
          onClose={() => openSession(null)}
        />
      )}
      {shownSession !== null && !shownSession.dispatch && (
        <Detail
          session={shownSession}
          sessionsById={sessionsById}
          groupName={groupNames.get(shownSession.group_id) ?? ""}
          mateUpdates={firstMate?.updates ?? []}
          updatesVersion={updatesVersion}
          filesVersion={filesVersion}
          onOpenSession={openSessionById}
          onChanged={refresh}
          onClose={() => openSession(null)}
        />
      )}
      {openedPane !== null && <PaneSheet pane={openedPane} filesVersion={filesVersion} onChanged={refresh} onClose={() => setOpenedPane(null)} />}
      {dialog === "new" && (
        <NewSheet onClose={() => setDialog(null)} onCreated={handleCreated} />
      )}
      {dialog === "button" && (
        <ButtonSheet
          button={editedButton}
          projects={projects}
          hasRepeat={(editedButton === null ? (buttons ?? []) : [editedButton]).some((button) => button.repeats !== undefined)}
          onChanged={refresh}
          onToast={showToast}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "model" && settings !== null && (
        <ModelSheet settings={settings} onChanged={refresh} onToast={showToast} onClose={() => setDialog(null)} />
      )}
      {toast !== null && (
        <div className="toast" role="status">
          {toast.text}
        </div>
      )}
    </div>
  );
}
