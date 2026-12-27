import ScreenHead from "./ScreenHead";
import { Status, formatRam, isRamLow } from "./api";
import { Icon } from "./icons";

function getCapacityTexts(status: Status): string[] {
  const most = status.max_running === null ? "" : `/${status.max_running}`;
  return [
    `RAM free ${status.ram_free_percent}%`,
    `sessions ${formatRam(status.sessions_ram_mb ?? 0)}`,
    `Running ${status.running}${most}`,
    `Queue ${status.queued}`,
  ];
}

interface ToolbarProps {
  status: Status | null;
  onNew: () => void;
}

export default function Toolbar({ status, onNew }: ToolbarProps) {
  const texts = status === null ? [] : getCapacityTexts(status);
  return (
    <ScreenHead title="Board" testId="toolbar">
      {status !== null && (
        <ul className="board-capacity cut num" aria-label="Capacity" title={texts.join(", ")}>
          {texts.map((text, index) => (
            <li key={text} data-low={index === 0 && isRamLow(status)}>
              {text}
            </li>
          ))}
        </ul>
      )}
      <button type="button" className="btn btn-primary" onClick={onNew}>
        <Icon name="plus" />
        New
      </button>
    </ScreenHead>
  );
}
