import { Icon } from "./icons";
import { Status, formatRam, isRamLow } from "./api";

interface ToolbarProps {
  status: Status | null;
  onEditGroups: () => void;
  onNew: () => void;
}

export default function Toolbar({ status, onEditGroups, onNew }: ToolbarProps) {
  return (
    <header className="toolbar" data-testid="toolbar">
      <h1 className="t-large-title tb-title">Board</h1>
      {status && (
        <ul className="stats" aria-label="Capacity">
          <li className={`pill ${isRamLow(status) ? "hue-rose" : "hue-gray"}`}>
            <span>RAM free {status.ram_free_percent}%</span>
          </li>
          <li className="pill hue-gray">
            <span>sessions {formatRam(status.sessions_ram_mb ?? 0)}</span>
          </li>
          <li className="pill hue-gray">
            <span>
              Running {status.running}
              {status.max_running === null ? "" : `/${status.max_running}`}
            </span>
          </li>
          <li className="pill hue-gray">
            <span>Queue {status.queued}</span>
          </li>
        </ul>
      )}
      <button type="button" className="icon-btn" aria-label="Edit groups" title="Edit Groups" onClick={onEditGroups}>
        <Icon name="pencil" />
      </button>
      <button type="button" className="btn" onClick={onNew}>
        <Icon name="plus" />
        New
      </button>
    </header>
  );
}
