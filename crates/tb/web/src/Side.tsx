import { Icon, IconName } from "./icons";
import { ModelSettings, Project, Status, isRamLow } from "./api";

export const SCREENS = ["home", "board", "pages", "history", "projects", "audit"] as const;

export type Screen = (typeof SCREENS)[number];

const TABS: { id: Screen; label: string; icon: IconName }[] = [
  { id: "home", label: "Home", icon: "home" },
  { id: "board", label: "Board", icon: "board" },
  { id: "pages", label: "Pages", icon: "page" },
  { id: "history", label: "History", icon: "history" },
  { id: "audit", label: "Prompt Audit", icon: "checks" },
];

const PROJECTS_TAB_ID = "projects-tab";
const LATEST_PROJECTS = 7;

type ProjectState = "needs" | "running" | "quiet";

const STATE_HUES: Record<ProjectState, string> = { needs: "hue-peach", running: "hue-mint", quiet: "hue-gray" };

function getRoomText(status: Status): string | null {
  if (isRamLow(status)) {
    const app = status.ram_apps?.[0]?.name;
    return app ? `Low. Close ${app} or old tabs` : "Low. Close old tabs";
  }
  const room = status.room_for_runs;
  if (room === undefined) return null;
  return room === 0 ? "Full for now" : `Room for ${room} more ${room === 1 ? "run" : "runs"}`;
}

function RamMeter({ status }: { status: Status }) {
  const roomText = getRoomText(status);
  return (
    <div className="ram">
      <span className="t-footnote">RAM {status.ram_free_percent}% free</span>
      <div className="meter" data-low={isRamLow(status)}>
        <i style={{ width: `${100 - status.ram_free_percent}%` }} />
      </div>
      {roomText && <span className="t-footnote subtle">{roomText}</span>}
    </div>
  );
}

function getModelText({ model, effort, models }: ModelSettings): string {
  return `${models.find((known) => known.id === model)?.name ?? model}, ${effort}`;
}

interface TabButtonProps {
  id?: string;
  screen: Screen;
  label: string;
  icon: IconName;
  isSelected: boolean;
  count?: number;
  onSelect: (screen: Screen) => void;
}

function TabButton({ id, screen, label, icon, isSelected, count = 0, onSelect }: TabButtonProps) {
  return (
    <button
      type="button"
      id={id}
      className="side-row"
      role="tab"
      data-testid={`tab-${screen}`}
      aria-selected={isSelected}
      title={label}
      onClick={() => onSelect(screen)}
    >
      <Icon name={icon} />
      <span>{label}</span>
      {count > 0 && <span className="badge">{count}</span>}
    </button>
  );
}

interface SideProps {
  screen: Screen;
  status: Status | null;
  projects: Project[] | null;
  needsCount: number;
  needingProjectIds: Set<number | null | undefined>;
  runningProjectIds: Set<number | null | undefined>;
  settings: ModelSettings | null;
  onSelectScreen: (screen: Screen) => void;
  onSelectProject: (projectId: number) => void;
  onEditModel: () => void;
}

export default function Side({
  screen,
  status,
  projects,
  needsCount,
  needingProjectIds,
  runningProjectIds,
  settings,
  onSelectScreen,
  onSelectProject,
  onEditModel,
}: SideProps) {
  function getState(project: Project): ProjectState {
    if (needingProjectIds.has(project.id)) return "needs";
    return runningProjectIds.has(project.id) ? "running" : "quiet";
  }

  return (
    <aside className="side">
      <p className="side-brand">Taskboard</p>
      <div role="tablist" aria-label="View" aria-orientation="vertical" aria-owns={PROJECTS_TAB_ID}>
        {TABS.map((tab) => (
          <TabButton
            key={tab.id}
            screen={tab.id}
            label={tab.label}
            icon={tab.icon}
            isSelected={screen === tab.id}
            count={tab.id === "home" ? needsCount : 0}
            onSelect={onSelectScreen}
          />
        ))}
      </div>
      <p className="side-label">Projects</p>
      {(projects ?? []).slice(0, LATEST_PROJECTS).map((project) => {
        const state = getState(project);
        return (
          <button
            key={project.id}
            type="button"
            className="side-row"
            data-testid={`project-${project.id}`}
            data-state={state}
            title={project.name}
            onClick={() => onSelectProject(project.id)}
          >
            <i className={`dot ${STATE_HUES[state]}`} />
            <span>{project.name}</span>
          </button>
        );
      })}
      <TabButton
        id={PROJECTS_TAB_ID}
        screen="projects"
        label={projects === null || projects.length < 2 ? "All Projects" : `All ${projects.length} Projects`}
        icon="folder"
        isSelected={screen === "projects"}
        onSelect={onSelectScreen}
      />
      <div className="side-end">
        {settings && (
          <button type="button" className="side-row" title="Model of New Sessions" aria-haspopup="dialog" onClick={onEditModel}>
            <Icon name="sliders" />
            <span>{getModelText(settings)}</span>
          </button>
        )}
        {status && <RamMeter status={status} />}
      </div>
    </aside>
  );
}
