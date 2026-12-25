import { useState } from "react";
import { HerdrPane, Project, Session, SessionVerdict, sendRequest } from "./api";
import { formatMoment } from "./moments";
import { getPaneTitle, getProjectName, getRunProject } from "./runs";

const VERDICT_HUES: Record<string, string> = { PASS: "hue-mint", DONE: "hue-mint", FAIL: "hue-rose", BLOCKED: "hue-peach" };

function getResultLine(verdict: SessionVerdict | null | undefined, place: string, older = 0): string {
  return [
    verdict?.text,
    place,
    verdict && formatMoment(verdict.at),
    older > 0 && `${older} older ${older === 1 ? "result" : "results"}`,
  ]
    .filter(Boolean)
    .join(" · ");
}

interface ReadyRowProps {
  testId: string;
  title: string;
  word: string | null | undefined;
  about: string;
  onCommit?: () => Promise<string | null>;
  onDone: () => Promise<string | null>;
  onOpen: () => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

function ReadyRow({ testId, title, word, about, onCommit, onDone, onOpen, onChanged, onToast }: ReadyRowProps) {
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function runRequest(request: () => Promise<string | null>, toast?: string) {
    setIsBusy(true);
    const error = await request();
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return;
    onChanged();
    if (toast) onToast(toast);
  }

  return (
    <div className="ready-row" data-testid={testId}>
      <span className={`pill ${VERDICT_HUES[word ?? ""] ?? "hue-gray"}`}>
        <span>{word ?? "Finished"}</span>
      </span>
      <div className="need-text">
        <span className="cell-title">{title}</span>
        <span className="cell-sub">{about}</span>
      </div>
      <div className="actions">
        {onCommit && (
          <button
            type="button"
            className="btn btn-tinted btn-sm"
            disabled={isBusy}
            onClick={() => runRequest(onCommit, "Sent: Commit and Push")}
          >
            Commit and Push
          </button>
        )}
        <button type="button" className="btn btn-gray btn-sm" onClick={onOpen}>
          Open
        </button>
        <button type="button" className="btn btn-plain btn-sm" disabled={isBusy} onClick={() => runRequest(onDone)}>
          Done
        </button>
      </div>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
    </div>
  );
}

interface ReadyToReadProps {
  runs: Session[] | null;
  panes: HerdrPane[];
  projects: Project[] | null;
  onOpenRun: (session: Session) => void;
  onOpenPane: (pane: HerdrPane) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function ReadyToRead({ runs, panes, projects, onOpenRun, onOpenPane, onChanged, onToast }: ReadyToReadProps) {
  return (
    <section className="home-part is-ready" aria-label="Ready to Read">
      <div className="part-head">
        <h2 className="t-headline">Ready to Read</h2>
        {runs !== null && <span className="t-footnote subtle num">{runs.length + panes.length}</span>}
      </div>
      {runs === null ? (
        <div className="skel part-skel" />
      ) : (
        <div className="card card-flush rows">
          {runs.length + panes.length === 0 && <p className="part-empty">Nothing to read. Finished runs land here.</p>}
          {runs.map((session) => (
            <ReadyRow
              key={session.id}
              testId={`run-${session.id}`}
              title={session.title}
              word={session.verdict?.word}
              about={getResultLine(session.verdict, getRunProject(projects, session), session.older?.length)}
              onCommit={
                session.code ? () => sendRequest(`/api/sessions/${session.id}/send`, "POST", { text: "Commit and push it" }) : undefined
              }
              onDone={() => sendRequest(`/api/sessions/${session.id}/done`, "POST")}
              onOpen={() => onOpenRun(session)}
              onChanged={onChanged}
              onToast={onToast}
            />
          ))}
          {panes.map((pane) => (
            <ReadyRow
              key={pane.pane}
              testId={`pane-${pane.pane}`}
              title={getPaneTitle(pane)}
              word={pane.verdict?.word}
              about={getResultLine(pane.verdict, `${getProjectName(projects, pane.project_id, pane.cwd)} · yours in herdr`)}
              onDone={() => sendRequest("/api/herdr/done", "POST", { pane: pane.pane })}
              onOpen={() => onOpenPane(pane)}
              onChanged={onChanged}
              onToast={onToast}
            />
          ))}
        </div>
      )}
    </section>
  );
}
