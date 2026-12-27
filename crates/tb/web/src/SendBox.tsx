import { KeyboardEvent, MouseEvent, useEffect, useRef } from "react";
import LaunchStrip from "./LaunchStrip";
import LowRamNotice from "./LowRamNotice";
import SlashField from "./SlashField";
import { Project, Session } from "./api";
import { getProjectName, isRunRunning } from "./runs";
import { SendBoxState } from "./useSendBox";

function getPressedDigit(event: globalThis.KeyboardEvent): number | null {
  const digit = event.altKey ? /^Digit([123])$/.exec(event.code)?.[1] : undefined;
  return digit === undefined ? null : Number(digit);
}

interface TargetProps {
  box: SendBoxState;
  projects: Project[] | null;
}

function ProjectSelect({ box, projects }: TargetProps) {
  const { target, pickProject } = box;
  const isUnknown = target.state === "empty" || target.state === "checking";
  return (
    <select
      className="input command-where"
      aria-label="Project"
      title="Runs in"
      value={(isUnknown ? null : target.projectId) ?? ""}
      onChange={(event) => event.target.value !== "" && pickProject(Number(event.target.value))}
    >
      <option value="">{isUnknown ? "Find It for Me" : "Another Project"}</option>
      {(projects ?? []).map((project) => (
        <option key={project.id} value={project.id}>
          {project.name}
        </option>
      ))}
    </select>
  );
}

function Choices({ box, projects }: TargetProps) {
  const { target, chooseProject } = box;

  function chooseByKey(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.ctrlKey || !/^[123]$/.test(event.key)) return;
    const projectId = target.three[Number(event.key) - 1];
    if (projectId === undefined) return;
    event.preventDefault();
    chooseProject(projectId);
  }

  return (
    <div className="command-choices">
      <span>{target.isRisky ? "This can touch something live. Where?" : "Where should this run?"}</span>
      <div role="group" aria-label="Likely projects" onKeyDown={chooseByKey}>
        {target.three.map((projectId, index) => (
          <button key={projectId} type="button" className="btn" data-choice onClick={() => chooseProject(projectId)}>
            <span className="cut">{getProjectName(projects, projectId, "")}</span>
            <kbd>{index + 1}</kbd>
          </button>
        ))}
      </div>
    </div>
  );
}

function TargetState({ box, projects }: TargetProps) {
  const { target, failure } = box;
  if (failure !== null) {
    return (
      <p className="err command-state" role="alert">
        {failure}
      </p>
    );
  }
  if (target.state === "unsure") return <Choices box={box} projects={projects} />;
  if (target.state === "checking") {
    return (
      <p className="command-state">
        <span className="spin" />
        <span>Finding the project…</span>
      </p>
    );
  }
  if (target.isPicked) return <p className="command-state">You picked it</p>;
  return target.state === "sure" && target.isAgreed ? <p className="command-state">Both votes agree</p> : null;
}

interface SendBoxProps {
  box: SendBoxState;
  projects: Project[] | null;
  sessions: Session[];
  hasSheet: boolean;
}

export default function SendBox({ box, projects, sessions, hasSheet }: SendBoxProps) {
  const { draft, target, launch, lowRamStop, focusRequest, clearFocusRequest } = box;
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const areaRef = useRef<HTMLDivElement>(null);
  const folder = projects?.find((project) => project.id === target.projectId)?.folder ?? "";

  function takeCursor() {
    if (!hasSheet && !document.activeElement?.matches("input, textarea, select")) fieldRef.current?.focus();
  }

  useEffect(takeCursor, []);

  useEffect(() => {
    if (focusRequest === null) return;
    const area = areaRef.current;
    const choice = area?.querySelector<HTMLElement>("[data-choice]") ?? area?.querySelector("select");
    if (!hasSheet) (focusRequest.place === "choice" ? choice : fieldRef.current)?.focus();
    clearFocusRequest();
  }, [focusRequest]);

  useEffect(() => {
    function handleKey(event: globalThis.KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing || hasSheet) return;
      if (event.key === "Escape" && launch !== null) {
        event.preventDefault();
        box.stopLaunch();
        return;
      }
      const digit = getPressedDigit(event);
      const offered = launch !== null ? launch.others : target.state === "unsure" && lowRamStop === null ? target.three : [];
      if (digit === null || offered.length === 0) return;
      event.preventDefault();
      const projectId = offered[digit - 1];
      if (projectId === undefined) return;
      if (launch !== null) box.changeLaunch(projectId);
      else box.chooseProject(projectId);
    }
    window.addEventListener("keydown", handleKey);
    window.addEventListener("focus", takeCursor);
    return () => {
      window.removeEventListener("keydown", handleKey);
      window.removeEventListener("focus", takeCursor);
    };
  });

  function runByKey(event: KeyboardEvent) {
    if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey) || event.defaultPrevented) return;
    event.preventDefault();
    box.run();
  }

  function focusField(event: MouseEvent) {
    if (event.target === event.currentTarget) fieldRef.current?.focus();
  }

  return (
    <div ref={areaRef} className="command-box">
      {launch !== null ? (
        <LaunchStrip
          launch={launch}
          projects={projects}
          hasOtherRun={sessions.some(
            (session) => isRunRunning(session) && session.id !== launch.session.id && session.project_id === launch.session.project_id,
          )}
          isBusy={box.isBusy}
          onChange={box.changeLaunch}
          onStop={box.stopLaunch}
        />
      ) : lowRamStop !== null ? (
        <LowRamNotice lowRam={lowRamStop.lowRam} onLater={box.clearStop} onStartAnyway={box.startAnyway} />
      ) : (
        <TargetState box={box} projects={projects} />
      )}
      <div className="command" onClick={focusField}>
        <b aria-hidden="true">❯</b>
        <div className="command-words" onKeyDown={runByKey}>
          <SlashField
            inputRef={fieldRef}
            isMultiline
            rows={1}
            ariaLabel="What should an agent do?"
            placeholder="What should an agent do?"
            repo={folder}
            value={draft}
            onValueChange={box.changeDraft}
          />
        </div>
        <ProjectSelect box={box} projects={projects} />
        <button type="button" className={draft.trim() === "" ? "btn" : "btn btn-primary"} aria-keyshortcuts="Meta+Enter" disabled={box.isBusy} onClick={box.run}>
          Run<kbd aria-hidden="true">⌘↵</kbd>
        </button>
      </div>
    </div>
  );
}
