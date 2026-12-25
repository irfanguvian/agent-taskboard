import { useEffect, useRef, useState } from "react";
import { Answer, LowRam, Project, ProjectGuess, Session, StartedRun, askServer } from "./api";

const GUESS_WAIT_MS = 700;
const GUESS_FROM_LETTERS = 4;

export interface Target {
  state: "empty" | "checking" | "sure" | "unsure";
  projectId: number | null;
  three: number[];
  isPicked: boolean;
  isRisky: boolean;
  isAgreed: boolean;
}

export interface Launch {
  session: Session;
  others: number[];
  startedAt: number;
  wasListed: boolean;
  failure: string | null;
}

export interface LowRamStop {
  lowRam: LowRam;
  projectId: number;
}

const EMPTY_TARGET: Target = { state: "empty", projectId: null, three: [], isPicked: false, isRisky: false, isAgreed: false };

function getLaunch({ session, others }: StartedRun): Launch {
  return { session, others, startedAt: Date.now(), wasListed: false, failure: null };
}

function isGone(answer: Answer<unknown>): boolean {
  return answer.status === 404 || answer.status === 409;
}

function followLaunch(launch: Launch | null, sessions: Session[]): Launch | null {
  if (launch === null) return null;
  const listed = sessions.find((session) => session.id === launch.session.id);
  if (listed === undefined) return launch.wasListed ? null : launch;
  if (!listed.held) return null;
  return launch.wasListed ? launch : { ...launch, wasListed: true };
}

interface SendBoxOptions {
  projects: Project[] | null;
  sessions: Session[];
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function useSendBox({ projects, sessions, onChanged, onToast }: SendBoxOptions) {
  const [draft, setDraft] = useState("");
  const [target, setTarget] = useState<Target>(EMPTY_TARGET);
  const [launch, setLaunch] = useState<Launch | null>(null);
  const [lowRamStop, setLowRamStop] = useState<LowRamStop | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [focusRequest, setFocusRequest] = useState<{ place: "box" | "choice" } | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  const latest = useRef({ draft, target, projects });
  const isAsking = useRef(false);
  const isRunWanted = useRef(false);
  const guessTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const guessCall = useRef<AbortController | null>(null);
  latest.current.projects = projects;

  useEffect(() => setLaunch((current) => followLaunch(current, sessions)), [sessions]);
  useEffect(() => stopGuess, []);

  function putDraft(text: string) {
    latest.current.draft = text;
    setDraft(text);
  }

  function putTarget(next: Target) {
    latest.current.target = next;
    setTarget(next);
  }

  function stopGuess() {
    clearTimeout(guessTimer.current);
    guessCall.current?.abort();
    guessCall.current = null;
    isRunWanted.current = false;
  }

  function clearStop() {
    setFailure(null);
    setLowRamStop(null);
  }

  function getKnownIds(ids: number[]): number[] {
    return ids.filter((id) => latest.current.projects?.some((project) => project.id === id));
  }

  function getAnsweredTarget(guess: ProjectGuess | null): Target {
    if (guess === null) return { ...EMPTY_TARGET, state: "unsure", three: (latest.current.projects ?? []).slice(0, 3).map((project) => project.id) };
    const isSure = guess.state === "sure" && guess.project_id !== null;
    return {
      state: isSure ? "sure" : "unsure",
      projectId: isSure ? guess.project_id : null,
      three: getKnownIds(guess.three).slice(0, 3),
      isPicked: false,
      isRisky: guess.risky,
      isAgreed: guess.votes === 2,
    };
  }

  async function askProject() {
    clearTimeout(guessTimer.current);
    const call = new AbortController();
    guessCall.current = call;
    putTarget({ ...latest.current.target, state: "checking" });
    const answer = await askServer<ProjectGuess>("/api/guess", "POST", { text: latest.current.draft.trim() }, call.signal);
    if (guessCall.current !== call) return;
    guessCall.current = null;
    putTarget(getAnsweredTarget(answer.body));
    if (!isRunWanted.current) return;
    isRunWanted.current = false;
    run();
  }

  function changeDraft(text: string) {
    putDraft(text);
    clearStop();
    if (latest.current.target.isPicked) return;
    stopGuess();
    if (text.trim().length < GUESS_FROM_LETTERS) {
      putTarget(EMPTY_TARGET);
      return;
    }
    putTarget({ ...latest.current.target, state: "checking" });
    guessTimer.current = setTimeout(askProject, GUESS_WAIT_MS);
  }

  function pickProject(projectId: number) {
    stopGuess();
    clearStop();
    putTarget({ ...EMPTY_TARGET, state: "sure", projectId, isPicked: true });
  }

  async function startRun(projectId: number, force = false) {
    if (isAsking.current) return;
    isAsking.current = true;
    setIsBusy(true);
    clearStop();
    setFocusRequest({ place: "box" });
    const words = latest.current.draft;
    const answer = await askServer<StartedRun>("/api/go", "POST", { text: words.trim(), project_id: projectId, force });
    isAsking.current = false;
    setIsBusy(false);
    const isSameDraft = latest.current.draft === words;
    if (answer.body === null) {
      setLaunch(null);
      if (answer.lowRam !== null && isSameDraft) setLowRamStop({ lowRam: answer.lowRam, projectId });
      else setFailure(answer.error);
      return;
    }
    setLaunch(getLaunch(answer.body));
    if (isSameDraft) {
      stopGuess();
      putDraft("");
      putTarget(EMPTY_TARGET);
    }
    onChanged();
  }

  function run() {
    if (latest.current.draft.trim() === "") {
      setFocusRequest({ place: "box" });
      return;
    }
    const { state, projectId } = latest.current.target;
    if (state === "sure" && projectId !== null) {
      startRun(projectId);
    } else if (state === "unsure") {
      setLaunch(null);
      setFocusRequest({ place: "choice" });
    } else {
      isRunWanted.current = true;
      if (guessCall.current === null) askProject();
    }
  }

  function chooseProject(projectId: number) {
    pickProject(projectId);
    startRun(projectId);
  }

  async function moveRun(sessionId: number, projectId: number): Promise<Answer<StartedRun>> {
    const answer = await askServer<StartedRun>(`/api/sessions/${sessionId}/move`, "POST", { project_id: projectId });
    const started = answer.body;
    if (started !== null) {
      setLaunch((current) => (current?.session.id === sessionId ? getLaunch(started) : current));
      const name = latest.current.projects?.find((project) => project.id === projectId)?.name;
      if (name) onToast(`Now in ${name}`);
      onChanged();
    }
    return answer;
  }

  function endLaunchAction(sessionId: number, answer: Answer<unknown>) {
    isAsking.current = false;
    setIsBusy(false);
    if (answer.error === null) return;
    if (isGone(answer)) {
      setLaunch((current) => (current?.session.id === sessionId ? null : current));
      setFailure(answer.error);
      onChanged();
      return;
    }
    setLaunch((current) => (current?.session.id === sessionId ? { ...current, failure: answer.error } : current));
  }

  function startLaunchAction(): boolean {
    if (isAsking.current) return false;
    isAsking.current = true;
    setIsBusy(true);
    setFocusRequest({ place: "box" });
    return true;
  }

  async function changeLaunch(projectId: number) {
    if (launch === null || !startLaunchAction()) return;
    const sessionId = launch.session.id;
    endLaunchAction(sessionId, await moveRun(sessionId, projectId));
  }

  async function stopLaunch() {
    if (launch === null || !startLaunchAction()) return;
    const sessionId = launch.session.id;
    const keep = latest.current.draft.trim() !== "";
    const answer = await askServer<{ text: string }>(`/api/sessions/${sessionId}/take-back`, "POST", { keep });
    endLaunchAction(sessionId, answer);
    if (answer.body === null) return;
    setLaunch((current) => (current?.session.id === sessionId ? null : current));
    if (!keep) {
      const typed = latest.current.draft;
      changeDraft(typed.trim() === "" ? answer.body.text : `${answer.body.text}\n${typed}`);
    }
    onToast(keep ? "Stopped. Your words are in History" : "Stopped, nothing was sent");
    onChanged();
  }

  return {
    draft,
    target,
    launch,
    lowRamStop,
    failure,
    focusRequest,
    isBusy,
    changeDraft,
    pickProject,
    chooseProject,
    run,
    moveRun,
    changeLaunch,
    stopLaunch,
    clearStop,
    startAnyway: () => lowRamStop !== null && startRun(lowRamStop.projectId, true),
    askFocus: () => setFocusRequest({ place: "box" }),
    clearFocusRequest: () => setFocusRequest(null),
  };
}

export type SendBoxState = ReturnType<typeof useSendBox>;
