import { FormEvent, useState } from "react";
import Sheet from "./Sheet";
import FolderField from "./FolderField";
import SlashField from "./SlashField";
import { NewSession, sendRequest } from "./api";

interface NewSheetProps {
  onClose: () => void;
  onCreated: () => void;
}

export default function NewSheet({ onClose, onCreated }: NewSheetProps) {
  const [draft, setDraft] = useState<NewSession>({ title: "", repo: "", prompt: "" });
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const isComplete = draft.title.trim() !== "" && draft.prompt.trim() !== "";

  async function submitDraft(event: FormEvent) {
    event.preventDefault();
    if (!isComplete) return;
    setBusy(true);
    const repo = draft.repo.trim();
    const error = await sendRequest("/api/sessions", "POST", {
      title: draft.title.trim(),
      ...(repo === "" ? {} : { repo }),
      prompt: draft.prompt,
      orchestrator: true,
    });
    setBusy(false);
    setFailure(error);
    if (error === null) onCreated();
  }

  return (
    <Sheet labelledBy="new-title" onClose={onClose}>
      <form className="sheet-form" onSubmit={submitDraft}>
        <h2 className="sheet-title" id="new-title">
          New
        </h2>
        <div className="field">
          <label htmlFor="new-title-field">Title</label>
          <input
            id="new-title-field"
            autoFocus
            value={draft.title}
            onChange={(event) => setDraft({ ...draft, title: event.target.value })}
          />
        </div>
        <div className="field">
          <label htmlFor="new-repo">Repo folder</label>
          <FolderField id="new-repo" value={draft.repo} onValueChange={(repo) => setDraft((current) => ({ ...current, repo }))} />
        </div>
        <div className="field">
          <label htmlFor="new-prompt">Prompt</label>
          <SlashField
            id="new-prompt"
            isMultiline
            rows={6}
            repo={draft.repo}
            placeholder="Type / for skills"
            value={draft.prompt}
            onValueChange={(prompt) => setDraft((current) => ({ ...current, prompt }))}
          />
        </div>
        {failure !== null && (
          <p className="err" role="alert">
            {failure}
          </p>
        )}
        <div className="sheet-actions">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy || !isComplete}>
            Create session
          </button>
        </div>
      </form>
    </Sheet>
  );
}
