import { FormEvent, useState } from "react";
import Sheet from "./Sheet";
import { ModelSettings, sendRequest } from "./api";

interface ModelSheetProps {
  settings: ModelSettings;
  onChanged: () => void;
  onToast: (text: string) => void;
  onClose: () => void;
}

export default function ModelSheet({ settings, onChanged, onToast, onClose }: ModelSheetProps) {
  const [model, setModel] = useState(settings.model);
  const [effort, setEffort] = useState(settings.effort);
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function saveModel(event: FormEvent) {
    event.preventDefault();
    setIsBusy(true);
    const error = await sendRequest("/api/settings", "POST", { model, effort });
    setIsBusy(false);
    setFailure(error);
    if (error !== null) return;
    onToast("Model Saved");
    onChanged();
    onClose();
  }

  return (
    <Sheet labelledBy="model-title" onClose={onClose}>
      <form className="sheet-form" onSubmit={saveModel}>
        <h2 className="sheet-title" id="model-title">
          Model of New Sessions
        </h2>
        <div className="field">
          <label htmlFor="model-name">Model</label>
          <select id="model-name" autoFocus value={model} onChange={(event) => setModel(event.target.value)}>
            {settings.models.map((known) => (
              <option key={known.id} value={known.id}>
                {known.name}
              </option>
            ))}
          </select>
        </div>
        <div className="field">
          <label htmlFor="model-effort">Effort</label>
          <select id="model-effort" value={effort} onChange={(event) => setEffort(event.target.value)}>
            {settings.efforts.map((known) => (
              <option key={known}>{known}</option>
            ))}
          </select>
          <p className="hint">For every session the board starts from now on. Sessions you open yourself in herdr keep their own model.</p>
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
          <button type="submit" className="btn btn-primary" disabled={isBusy}>
            Save
          </button>
        </div>
      </form>
    </Sheet>
  );
}
