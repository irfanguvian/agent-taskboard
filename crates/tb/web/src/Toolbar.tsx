import { Icon } from "./icons";
import { Group, Status, formatRam } from "./api";

export type Tab = "board" | "pages" | "reminders" | "history";

const TABS: { id: Tab; label: string }[] = [
  { id: "board", label: "Board" },
  { id: "pages", label: "Pages" },
  { id: "reminders", label: "Reminders" },
  { id: "history", label: "History" },
];

interface ToolbarProps {
  status: Status | null;
  groups: Group[];
  selectedGroupId: number | null;
  tab: Tab;
  onSelectGroup: (groupId: number | null) => void;
  onSelectTab: (tab: Tab) => void;
  onEditGroups: () => void;
  onNew: () => void;
}

export default function Toolbar({
  status,
  groups,
  selectedGroupId,
  tab,
  onSelectGroup,
  onSelectTab,
  onEditGroups,
  onNew,
}: ToolbarProps) {
  const totalWaiting = groups.reduce((total, group) => total + group.waiting, 0);
  const isRamLow = status !== null && status.ram_free_percent < status.min_free_percent;

  return (
    <header className="toolbar" data-testid="toolbar">
      <h1 className="t-large-title tb-title">Taskboard</h1>
      {status && (
        <ul className="stats" aria-label="Capacity">
          <li className={`pill ${isRamLow ? "hue-rose" : "hue-gray"}`}>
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
      <div className="seg" role="tablist" aria-label="View">
        {TABS.map((entry) => (
          <button
            key={entry.id}
            type="button"
            role="tab"
            data-testid={`tab-${entry.id}`}
            aria-selected={tab === entry.id}
            onClick={() => onSelectTab(entry.id)}
          >
            {entry.label}
          </button>
        ))}
      </div>
      <button type="button" className="btn" onClick={onNew}>
        <Icon name="plus" />
        New
      </button>
      <div className="group-chips" role="group" aria-label="Group filter">
        <button
          type="button"
          className="filter-chip"
          data-testid="group-all"
          data-waiting={String(totalWaiting > 0)}
          aria-pressed={selectedGroupId === null}
          onClick={() => onSelectGroup(null)}
        >
          All
        </button>
        {groups.map((group) => (
          <button
            key={group.id}
            type="button"
            className="filter-chip"
            data-testid={`group-${group.id}`}
            data-waiting={String(group.waiting > 0)}
            aria-pressed={selectedGroupId === group.id}
            onClick={() => onSelectGroup(group.id)}
          >
            <span className="chip-name">{group.name}</span>
          </button>
        ))}
        <button type="button" className="icon-btn" aria-label="Edit groups" onClick={onEditGroups}>
          <Icon name="pencil" />
        </button>
      </div>
    </header>
  );
}
