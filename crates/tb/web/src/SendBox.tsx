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

interface TargetRowProps {
  box: SendBoxState;
  projects: Project[] | null;
}

function ProjectSelect({ box, projects }: TargetRowProps) {
  const { target, pickProject } = box;
  return (
    <span className="target" data-set={target.state === "sure"}>
      <select
        aria-label="Project"
        value={target.projectId ?? ""}
        onChange={(event) => event.target.value !== "" && pickProject(Number(event.target.value))}
      >
        <option value="">{target.state === "empty" ? "Find It for Me" : "Another Project"}</option>
        {(projects ?? []).map((project) => (
          <option key={project.id} value={project.id}>
            {project.name}
          </option>
        ))}
      </select>
    </span>
  );
}

function Choices({ box, projects }: TargetRowProps) {
  const { target, chooseProject } = box;

  function chooseByKey(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.ctrlKey || !/^[123]$/.test(event.key)) return;
    const projectId = target.three[Number(event.key) - 1];
    if (projectId === undefined) return;
    event.preventDefault();
    chooseProject(projectId);
  }

  return (
    <div className="ask">
      <div className="ask-top">
        <span className="t-subheadline muted">{target.isRisky ? "This can touch something live. Where?" : "Where should this run?"}</span>
        <ProjectSelect box={box} projects={projects} />
      </div>
      <div className="picks" role="group" aria-label="Likely projects" onKeyDown={chooseByKey}>
        {target.three.map((projectId, index) => (
          <button key={projectId} type="button" className="btn btn-tinted btn-sm" data-choice onClick={() => chooseProject(projectId)}>
            <span>{getProjectName(projects, projectId, "")}</span>
            <kbd>{index + 1}</kbd>
          </button>
        ))}
      </div>
    </div>
  );
}

function TargetRow({ box, projects }: TargetRowProps) {
  const { target, failure, isBusy, run } = box;
  if (target.state === "unsure" && failure === null) return <Choices box={box} projects={projects} />;
  const isChecking = target.state === "checking";
  return (
    <div className="target-row">
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      <div className="send-row">
        {isChecking ? (
          <>
            <span className="spin" />
            <span className="t-subheadline muted">Finding the project…</span>
          </>
        ) : (
          <>
            <span className="t-subheadline muted">Runs in</span>
            <ProjectSelect box={box} projects={projects} />
            {target.isPicked && <span className="t-footnote subtle">You picked it</span>}
            {target.state === "sure" && target.isAgreed && <span className="t-footnote subtle">Both votes agree</span>}
          </>
        )}
        <div className="send-end">
          <kbd>⌘↵</kbd>
          <button type="button" className="btn" disabled={isBusy} onClick={run}>
            Run
          </button>
        </div>
      </div>
    </div>
  );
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
  const targetRef = useRef<HTMLDivElement>(null);
  const folder = projects?.find((project) => project.id === target.projectId)?.folder ?? "";

  function takeCursor() {
    if (!hasSheet && !document.activeElement?.matches("input, textarea, select")) fieldRef.current?.focus();
  }

  useEffect(takeCursor, []);

  useEffect(() => {
    if (focusRequest === null) return;
    const row = targetRef.current;
    const choice = row?.querySelector<HTMLElement>("[data-choice]") ?? row?.querySelector("select");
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
    if (event.target === event.currentTarget || event.target === targetRef.current) fieldRef.current?.focus();
  }

  return (
    <div className="send" onClick={focusField}>
      <div onKeyDown={runByKey}>
        <SlashField
          inputRef={fieldRef}
          isMultiline
          rows={2}
          className="send-text"
          ariaLabel="What should I run?"
          placeholder="What should I run?"
          repo={folder}
          value={draft}
          onValueChange={box.changeDraft}
        />
      </div>
      <div className="send-target" ref={targetRef}>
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
          <TargetRow box={box} projects={projects} />
        )}
      </div>
    </div>
  );
}
