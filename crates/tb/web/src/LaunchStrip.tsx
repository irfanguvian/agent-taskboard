import { useState } from "react";
import { Project } from "./api";
import { getProjectName, getRunProject } from "./runs";
import { Launch } from "./useSendBox";

const SEND_WINDOW_MS = 4000;

function LaunchBar({ startedAt }: { startedAt: number }) {
  const [animationDelay] = useState(() => `-${Date.now() - startedAt}ms`);
  return <i className="launch-bar" style={{ animationDuration: `${SEND_WINDOW_MS}ms`, animationDelay }} />;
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
    <div className="launch" data-testid="launch" role="status">
      <div className="launch-top">
        <span className="t-headline">Starts in {getRunProject(projects, launch.session)}</span>
        <span className="t-footnote">{launch.failure ?? (hasOtherRun ? "another run is there" : "not sent yet")}</span>
        <button type="button" className="btn btn-plain btn-sm" disabled={isBusy} onClick={onStop}>
          Stop<kbd>Esc</kbd>
        </button>
      </div>
      <div className="picks">
        {launch.others.map((projectId, index) => {
          const name = getProjectName(projects, projectId, "");
          return (
            <button
              key={projectId}
              type="button"
              className="btn btn-gray btn-sm"
              aria-label={`Change to ${name}`}
              disabled={isBusy}
              onClick={() => onChange(projectId)}
            >
              <span>{name}</span>
              <kbd>⌥{index + 1}</kbd>
            </button>
          );
        })}
      </div>
      <LaunchBar key={launch.session.id} startedAt={launch.startedAt} />
    </div>
  );
}
