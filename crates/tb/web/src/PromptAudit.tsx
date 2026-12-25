import { useState } from "react";
import ScreenHead from "./ScreenHead";
import { Audit, AuditPlace, AuditResult, approveAudit, sendRequest } from "./api";
import { formatDayAndHour } from "./moments";

const RESULT_PILLS: Record<AuditResult, { label: string; hue: string }> = {
  not_checked: { label: "Not Checked", hue: "hue-butter" },
  checked: { label: "Checked", hue: "hue-gray" },
  in_line: { label: "In Line", hue: "hue-gray" },
  checking: { label: "Checking", hue: "hue-sky" },
  needs_yes: { label: "Needs Your Yes", hue: "hue-peach" },
  nothing_to_change: { label: "Nothing to Change", hue: "hue-mint" },
  changing: { label: "Changing", hue: "hue-sky" },
  changed: { label: "Changed", hue: "hue-mint" },
  failed: { label: "Did Not Finish", hue: "hue-rose" },
};

const AT_WORK: AuditResult[] = ["in_line", "checking", "changing"];
const WITH_OPEN_RUN: AuditResult[] = ["in_line", "checking", "needs_yes", "changing", "failed"];

interface PlaceRowProps {
  place: AuditPlace;
  isBusy: boolean;
  onApprove: () => void;
  onCheckAgain: () => void;
  onOpenRun: (sessionId: number) => void;
}

function PlaceRow({ place, isBusy, onApprove, onCheckAgain, onOpenRun }: PlaceRowProps) {
  const { name, result, session_id: sessionId } = place;
  const { label, hue } = RESULT_PILLS[result] ?? RESULT_PILLS.not_checked;
  return (
    <tr>
      <td className="cell-title">{name}</td>
      <td className="subtle wide-only">{place.rules}</td>
      <td>{place.checked_at === null ? "Not yet" : formatDayAndHour(place.checked_at)}</td>
      <td>
        <span className={`pill ${hue}`}>
          <span>{label}</span>
        </span>
      </td>
      <td>
        <div className="actions">
          {result === "needs_yes" && (
            <button type="button" className="btn btn-tinted btn-sm" aria-label={`Approve ${name}`} disabled={isBusy} onClick={onApprove}>
              Approve
            </button>
          )}
          {result === "failed" && (
            <button type="button" className="btn btn-gray btn-sm" aria-label={`Check Again: ${name}`} disabled={isBusy} onClick={onCheckAgain}>
              Check Again
            </button>
          )}
          {sessionId !== null && WITH_OPEN_RUN.includes(result) && (
            <button type="button" className="btn btn-plain btn-sm" aria-label={`Open ${name}`} onClick={() => onOpenRun(sessionId)}>
              Open
            </button>
          )}
        </div>
      </td>
    </tr>
  );
}

interface PromptAuditProps {
  audit: Audit | null;
  isFailed: boolean;
  onOpenRun: (sessionId: number) => void;
  onChanged: () => void;
  onToast: (text: string) => void;
}

export default function PromptAudit({ audit, isFailed, onOpenRun, onChanged, onToast }: PromptAuditProps) {
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const places = audit?.places ?? [];

  async function runRequest(request: () => Promise<string | null>, toast?: string) {
    setIsBusy(true);
    const error = await request();
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return;
    if (toast) onToast(toast);
    onChanged();
  }

  const startAudit = (only?: { project_id: number }) => runRequest(() => sendRequest("/api/audit", "POST", only ?? {}));

  return (
    <div className="screen">
      <ScreenHead title="Prompt Audit" subtitle="Checks the rules and skills of every project against the model you use">
        {places.length > 0 && (
          <button
            type="button"
            className="btn"
            disabled={isBusy || places.every((place) => AT_WORK.includes(place.result))}
            onClick={() => startAudit()}
          >
            Audit All {places.length}
          </button>
        )}
      </ScreenHead>
      {audit?.is_new_model && (
        <p className="audit-note t-subheadline">You switched to a new model. Your prompts were last checked for the old one.</p>
      )}
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      {audit === null && isFailed && (
        <p className="err" role="alert">
          Couldn’t load the audit.
        </p>
      )}
      {audit === null && !isFailed && <div className="skel part-skel" />}
      {audit !== null && places.length === 0 && (
        <div className="card empty-state">
          <p className="empty-title">Nothing to Audit Yet</p>
          <p>A project shows here once it has a CLAUDE.md, a rule or a skill.</p>
        </div>
      )}
      {places.length > 0 && (
        <>
          <div className="card card-flush table-scroll">
            <table className="table project-table">
              <thead>
                <tr>
                  <th scope="col">Place</th>
                  <th scope="col" className="wide-only">
                    Rules
                  </th>
                  <th scope="col">Last Check</th>
                  <th scope="col">Result</th>
                  <th scope="col">
                    <span className="sr-only">Action</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {places.map((place) => (
                  <PlaceRow
                    key={place.project_id}
                    place={place}
                    isBusy={isBusy}
                    onApprove={() => runRequest(() => approveAudit(place.project_id), "Changes Approved")}
                    onCheckAgain={() => startAudit({ project_id: place.project_id })}
                    onOpenRun={onOpenRun}
                  />
                ))}
              </tbody>
            </table>
          </div>
          <p className="t-footnote subtle">Two run at a time while RAM is free. Nothing changes before you approve it.</p>
        </>
      )}
    </div>
  );
}
