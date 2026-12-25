import { HerdrPane, Project, Session, formatRam, formatRunTime } from "./api";
import { getPanePill, getPaneTitle, getProjectName, getRunDoing, getRunPill, getRunProject, getRunTime } from "./runs";

interface RunRowProps {
  testId: string;
  pill: { label: string; hue: string };
  title: string;
  about: string;
  ram?: string;
  time?: string;
  onOpen: () => void;
}

function RunRow({ testId, pill, title, about, ram, time, onOpen }: RunRowProps) {
  return (
    <button type="button" className="run-row" data-testid={testId} aria-haspopup="dialog" onClick={onOpen}>
      <span className={`pill ${pill.hue}`}>
        <span>{pill.label}</span>
      </span>
      <span className="need-text">
        <span className="cell-title">{title}</span>
        <span className="cell-sub">{about}</span>
      </span>
      {ram && <span className="num run-ram">{ram}</span>}
      {time && <span className="num">{time}</span>}
    </button>
  );
}

interface RunningListProps {
  runs: Session[] | null;
  panes: HerdrPane[];
  projects: Project[] | null;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
}

export default function RunningList({ runs, panes, projects, onOpenRun, onOpenPane }: RunningListProps) {
  return (
    <section className="home-part is-running" aria-label="Running">
      <div className="part-head">
        <h2 className="t-headline">Running</h2>
        {runs !== null && (
          <span className="t-footnote subtle">
            {runs.length} from the board, {panes.length} of yours in herdr
          </span>
        )}
      </div>
      {runs === null ? (
        <div className="skel part-skel" />
      ) : (
        <div className="card card-flush">
          {runs.length + panes.length === 0 && <p className="part-empty">Nothing runs now.</p>}
          {runs.map((session) => (
            <RunRow
              key={session.id}
              testId={`run-${session.id}`}
              pill={getRunPill(session)}
              title={session.title}
              about={[getRunDoing(session), getRunProject(projects, session)].filter(Boolean).join(" · ")}
              ram={session.ram_mb === null ? undefined : formatRam(session.ram_mb)}
              time={getRunTime(session)}
              onOpen={() => onOpenRun(session)}
            />
          ))}
          {panes.map((pane) => (
            <RunRow
              key={pane.pane}
              testId={`pane-${pane.pane}`}
              pill={getPanePill(pane)}
              title={getPaneTitle(pane)}
              about={`${pane.verdict?.text ?? "You opened it in herdr"} · ${getProjectName(projects, pane.project_id, pane.cwd)}`}
              ram={pane.ram_mb == null ? undefined : formatRam(pane.ram_mb)}
              time={pane.started_at == null ? undefined : formatRunTime(Date.now() / 1000 - pane.started_at)}
              onOpen={() => onOpenPane(pane)}
            />
          ))}
        </div>
      )}
    </section>
  );
}
