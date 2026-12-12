import { FormEvent, useState } from "react";
import Sheet from "./Sheet";
import SlashField from "./SlashField";
import Terminal from "./Terminal";
import { Icon } from "./icons";
import { HerdrPane, sendRequest } from "./api";

const PANE_STATE_PILLS: Record<HerdrPane["state"], { label: string; hue: string }> = {
  blocked: { label: "Waiting", hue: "hue-peach" },
  working: { label: "Working", hue: "hue-mint" },
  idle: { label: "Idle", hue: "hue-gray" },
  unknown: { label: "Unknown", hue: "hue-gray" },
};

function getPaneStatePill(state: HerdrPane["state"]): { label: string; hue: string } {
  return PANE_STATE_PILLS[state] ?? PANE_STATE_PILLS.unknown;
}

function getPaneTitle(pane: HerdrPane): string {
  return pane.title || pane.pane;
}

function PaneDetail({ pane, onClose }: { pane: HerdrPane; onClose: () => void }) {
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  async function sendToPane(event: FormEvent) {
    event.preventDefault();
    if (message.trim() === "") return;
    setBusy(true);
    const error = await sendRequest("/api/herdr/send", "POST", { pane: pane.pane, text: message });
    setBusy(false);
    setFailure(error);
    if (error === null) setMessage("");
  }

  return (
    <Sheet label={`Pane ${getPaneTitle(pane)}`} testId="herdr-detail" isBottom onClose={onClose}>
      <div className="card-head detail-head">
        <div className="detail-title">
          <h2 className="sheet-title">{getPaneTitle(pane)}</h2>
          <p className="t-footnote subtle">{pane.cwd}</p>
        </div>
        <div className="actions">
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
            <Icon name="x" />
          </button>
        </div>
      </div>

      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}

      <Terminal key={pane.pane} pane={pane.pane} />

      <form className="inline-form send-form" onSubmit={sendToPane}>
        <SlashField
          className="input"
          ariaLabel="Message to the pane"
          placeholder="Send a message · / for skills"
          repo={pane.cwd}
          opensUp
          value={message}
          onValueChange={setMessage}
        />
        <button type="submit" className="btn btn-tinted" disabled={busy || message.trim() === ""}>
          <Icon name="send" />
          Send
        </button>
      </form>
    </Sheet>
  );
}

export default function HerdrPanes({ panes }: { panes: HerdrPane[] }) {
  const [openedPane, setOpenedPane] = useState<HerdrPane | null>(null);

  return (
    <section className="herdr" aria-labelledby="herdr-title">
      <div className="column-head">
        <h2 className="t-headline" id="herdr-title">
          From herdr
        </h2>
        <span className="t-footnote subtle num">{panes.length}</span>
      </div>
      <div className="herdr-panes">
        {panes.map((pane) => {
          const statePill = getPaneStatePill(pane.state);
          return (
            <button
              key={pane.pane}
              type="button"
              className="card session-card"
              data-testid={`herdr-${pane.pane}`}
              data-waiting={String(pane.state === "blocked")}
              aria-haspopup="dialog"
              onClick={() => setOpenedPane(pane)}
            >
              <span className="cell-title">{getPaneTitle(pane)}</span>
              <span className="t-footnote subtle">{pane.cwd}</span>
              <span className={`pill card-pill ${statePill.hue}`}>
                <span>{statePill.label}</span>
              </span>
            </button>
          );
        })}
      </div>
      {openedPane && <PaneDetail pane={openedPane} onClose={() => setOpenedPane(null)} />}
    </section>
  );
}
