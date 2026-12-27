import { useState } from "react";
import ScreenHead from "./ScreenHead";
import { Audit, AuditPlace, AuditResult, approveAudit, sendRequest } from "./api";
import { formatDayAndHour } from "./moments";

const RESULT_STATES: Record<AuditResult, { label: string; state?: "needs" | "working" | "ready" | "failed" }> = {
  not_checked: { label: "Not Checked" },
  checked: { label: "Checked" },
  in_line: { label: "In Line" },
  checking: { label: "Checking", state: "working" },
  needs_yes: { label: "Needs Your Yes", state: "needs" },
  nothing_to_change: { label: "Nothing to Change", state: "ready" },
  changing: { label: "Changing", state: "working" },
  changed: { label: "Changed", state: "ready" },
  failed: { label: "Did Not Finish", state: "failed" },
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
  const { label, state } = RESULT_STATES[result] ?? RESULT_STATES.not_checked;
  return (
    <tr>
      <td>
        <b>{name}</b>
      </td>
      <td className="muted table-wide">{place.rules}</td>
      <td>{place.checked_at === null ? "Not yet" : formatDayAndHour(place.checked_at)}</td>
      <td>
        <span className="state" data-state={state}>
          {label}
        </span>
      </td>
      <td>
        <div className="table-actions">
          {result === "needs_yes" && (
            <button type="button" className="btn btn-primary" aria-label={`Approve ${name}`} disabled={isBusy} onClick={onApprove}>
              Approve
            </button>
          )}
          {result === "failed" && (
            <button type="button" className="btn" aria-label={`Check Again: ${name}`} disabled={isBusy} onClick={onCheckAgain}>
              Check Again
            </button>
          )}
          {sessionId !== null && WITH_OPEN_RUN.includes(result) && (
            <button type="button" className="btn" aria-label={`Open ${name}`} onClick={() => onOpenRun(sessionId)}>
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
    <>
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
      <div className="scroll">
        <div className="pad">
          {audit?.is_new_model && (
            <p className="table-note">You switched to a new model. Your prompts were last checked for the old one.</p>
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
          {audit === null && !isFailed && <div className="skel" />}
          {audit !== null && places.length === 0 && (
            <p className="empty">A project shows here once it has a CLAUDE.md, a rule or a skill.</p>
          )}
          {places.length > 0 && (
            <>
              <table className="table">
                <thead>
                  <tr>
                    <th scope="col">Place</th>
                    <th scope="col" className="table-wide">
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
              <p className="table-note subtle">Two run at a time while RAM is free. Nothing changes before you approve it.</p>
            </>
          )}
        </div>
      </div>
    </>
  );
}
