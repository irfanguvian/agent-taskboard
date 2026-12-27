import { useState } from "react";
import { Project } from "./api";
import { getProjectName, getRunProject } from "./runs";
import { Launch } from "./useSendBox";

function LaunchBar({ startedAt }: { startedAt: number }) {
  const [animationDelay] = useState(() => `-${Date.now() - startedAt}ms`);
  return <i className="command-launch-bar" style={{ animationDelay }} />;
}

interface LaunchStripProps {
  launch: Launch;
  projects: Project[] | null;
  hasOtherRun: boolean;
  isBusy: boolean;
  onChange: (projectId: number) => void;
  onStop: () => void;
}

export default function LaunchStrip({ launch, projects, hasOtherRun, isBusy, onChange, onStop }: LaunchStripProps) {
  return (
    <div className="command-launch" data-testid="launch" role="status">
      <span className="command-launch-text">
        Starts in <b>{getRunProject(projects, launch.session)}</b>
      </span>
      {launch.failure !== null ? (
        <span className="err">{launch.failure}</span>
      ) : (
        <span className="subtle">{hasOtherRun ? "another run is there" : "not sent yet"}</span>
      )}
      <span className="grow" />
      {launch.others.map((projectId, index) => {
        const name = getProjectName(projects, projectId, "");
        return (
          <button
            key={projectId}
            type="button"
            className="btn"
            aria-label={`Change to ${name}`}
            title={`Change to ${name}`}
            disabled={isBusy}
            onClick={() => onChange(projectId)}
          >
            <span className="cut">{name}</span>
            <kbd>⌥{index + 1}</kbd>
          </button>
        );
      })}
      <button type="button" className="btn" disabled={isBusy} onClick={onStop}>
        Stop<kbd>Esc</kbd>
      </button>
      <LaunchBar key={launch.session.id} startedAt={launch.startedAt} />
    </div>
  );
}
