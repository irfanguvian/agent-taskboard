import { FormEvent, KeyboardEvent, useState } from "react";
import { NewSession, sendRequest } from "./api";

interface NewSessionSheetProps {
  folders: string[];
  onClose: () => void;
  onCreated: () => void;
}

export default function NewSessionSheet({ folders, onClose, onCreated }: NewSessionSheetProps) {
  const [draft, setDraft] = useState<NewSession>({ title: "", repo: "", prompt: "" });
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const isComplete = draft.title.trim() !== "" && draft.repo.trim() !== "" && draft.prompt.trim() !== "";

  async function createSession(event: FormEvent) {
    event.preventDefault();
    if (!isComplete) return;
    setBusy(true);
    const error = await sendRequest("/api/sessions", "POST", {
      title: draft.title.trim(),
      repo: draft.repo.trim(),
      prompt: draft.prompt,
    });
    setBusy(false);
    setFailure(error);
    if (error === null) onCreated();
  }

  function closeOnEscape(event: KeyboardEvent) {
    if (event.key === "Escape") onClose();
  }

  return (
    <div
      className="scrim open"
      onKeyDown={closeOnEscape}
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <form className="sheet" role="dialog" aria-modal="true" aria-labelledby="new-session-title" onSubmit={createSession}>
        <h2 className="sheet-title" id="new-session-title">
          New session
        </h2>
        <div className="field">
          <label htmlFor="new-title">Title</label>
          <input
            id="new-title"
            autoFocus
            value={draft.title}
            onChange={(event) => setDraft({ ...draft, title: event.target.value })}
          />
        </div>
        <div className="field">
          <label htmlFor="new-repo">Repo folder</label>
          <input
            id="new-repo"
            list="known-folders"
            placeholder="/path/to/repo"
            value={draft.repo}
            onChange={(event) => setDraft({ ...draft, repo: event.target.value })}
          />
          <datalist id="known-folders">
            {folders.map((folder) => (
              <option key={folder} value={folder} />
            ))}
          </datalist>
        </div>
        <div className="field">
          <label htmlFor="new-prompt">Prompt</label>
          <textarea
            id="new-prompt"
            rows={6}
            value={draft.prompt}
            onChange={(event) => setDraft({ ...draft, prompt: event.target.value })}
          />
        </div>
        {failure !== null && (
          <p className="err" role="alert">
            {failure}
          </p>
        )}
        <div className="sheet-actions">
          <button type="button" className="btn btn-gray" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn" disabled={busy || !isComplete}>
            Create session
          </button>
        </div>
      </form>
    </div>
  );
}
