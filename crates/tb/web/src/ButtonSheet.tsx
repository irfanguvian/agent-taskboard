import { FormEvent, useEffect, useRef, useState } from "react";
import RepeatFields from "./RepeatFields";
import Sheet from "./Sheet";
import SlashField from "./SlashField";
import { Project, RepeatPlan, TaskButton, sendRequest } from "./api";
import { DAYS, isPlanned } from "./repeat";

interface ButtonSheetProps {
  button: TaskButton | null;
  projects: Project[] | null;
  hasRepeat: boolean;
  onChanged: () => void;
  onToast: (text: string) => void;
  onClose: () => void;
}

function getPlan(button: TaskButton | null): RepeatPlan {
  return {
    every_hours: button?.every_hours ?? 3,
    from: button?.from ?? "10:00",
    until: button?.until ?? "22:00",
    days: button?.days ?? DAYS.map(() => true),
  };
}

export default function ButtonSheet({ button, projects, hasRepeat, onChanged, onToast, onClose }: ButtonSheetProps) {
  const [name, setName] = useState(button?.name ?? "");
  const [chosenProjectId, setChosenProjectId] = useState(button?.project_id ?? null);
  const [prompt, setPrompt] = useState(button?.prompt ?? "");
  const [isRepeating, setIsRepeating] = useState(button?.repeats ?? false);
  const [plan, setPlan] = useState(() => getPlan(button));
  const [isAskingDelete, setIsAskingDelete] = useState(false);
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const actionsRef = useRef<HTMLDivElement>(null);
  const isAudit = button?.kind === "audit";
  const projectId = chosenProjectId ?? projects?.[0]?.id ?? null;
  const isProjectListed = projects?.some((project) => project.id === projectId) ?? false;
  const folder = projects?.find((project) => project.id === projectId)?.folder ?? "";
  const isRepeatShown = hasRepeat && !isAudit;
  const isComplete =
    name.trim() !== "" && prompt.trim() !== "" && (isAudit || projectId !== null) && (!isRepeatShown || !isRepeating || isPlanned(plan));

  useEffect(() => {
    if (document.activeElement === document.body) actionsRef.current?.querySelector<HTMLElement>("[data-first]")?.focus();
  }, [isAskingDelete]);

  async function changeButton(url: string, method: "POST" | "PATCH" | "DELETE", toast: string, body?: unknown) {
    setIsBusy(true);
    const error = await sendRequest(url, method, body);
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return;
    onToast(toast);
    onChanged();
    onClose();
  }

  function saveButton(event: FormEvent) {
    event.preventDefault();
    if (!isComplete || isAskingDelete) return;
    const fields = {
      name: name.trim(),
      icon: button?.icon ?? "folder",
      project_id: isAudit ? null : projectId,
      prompt: prompt.trim(),
      ...(isRepeatShown && { repeats: isRepeating, ...plan }),
    };
    if (button === null) changeButton("/api/buttons", "POST", "Button Saved", fields);
    else changeButton(`/api/buttons/${button.id}`, "PATCH", "Button Saved", fields);
  }

  return (
    <Sheet labelledBy="button-title" onClose={onClose}>
      <form className="sheet-form" onSubmit={saveButton}>
        <h2 className="sheet-title" id="button-title">
          {button?.name ?? "New Button"}
        </h2>
        <div className="field">
          <label htmlFor="button-name">Name</label>
          <input id="button-name" autoFocus={button === null} value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        {isAudit ? (
          <div className="field">
            <span className="field-label">Runs in</span>
            <p className="muted">Every project with rules</p>
          </div>
        ) : (
          <div className="field">
            <label htmlFor="button-project">Runs in</label>
            <select id="button-project" value={projectId ?? ""} onChange={(event) => setChosenProjectId(Number(event.target.value))}>
              {projectId !== null && !isProjectListed && <option value={projectId}>Same Project as Now</option>}
              {(projects ?? []).map((project) => (
                <option key={project.id} value={project.id}>
                  {project.name}
                </option>
              ))}
            </select>
          </div>
        )}
        <div className="field">
          <label htmlFor="button-prompt">Prompt</label>
          <SlashField
            id="button-prompt"
            isMultiline
            rows={2}
            repo={folder}
            placeholder="Type / for skills"
            value={prompt}
            onValueChange={setPrompt}
          />
        </div>
        {isRepeatShown && <RepeatFields isOn={isRepeating} plan={plan} onSwitch={setIsRepeating} onPlanChange={setPlan} />}
        {failure !== null && (
          <p className="err" role="alert">
            {failure}
          </p>
        )}
        <div className="sheet-actions button-actions" ref={actionsRef}>
          {button !== null && isAskingDelete ? (
            <>
              <p className="t-label">Delete this button?</p>
              <button
                key="delete"
                type="button"
                className="btn btn-danger-fill"
                disabled={isBusy}
                onClick={() => changeButton(`/api/buttons/${button.id}`, "DELETE", "Button Deleted")}
              >
                Delete
              </button>
              <button key="keep" type="button" className="btn btn-gray" data-first onClick={() => setIsAskingDelete(false)}>
                Keep
              </button>
            </>
          ) : (
            <>
              {button !== null && (
                <button key="ask" type="button" className="btn btn-plain" data-first onClick={() => setIsAskingDelete(true)}>
                  Delete Button
                </button>
              )}
              <button key="cancel" type="button" className="btn btn-gray" onClick={onClose}>
                Cancel
              </button>
              <button key="save" type="submit" className="btn" disabled={isBusy || !isComplete}>
                Save Button
              </button>
            </>
          )}
        </div>
      </form>
    </Sheet>
  );
}
