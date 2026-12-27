import { CSSProperties } from "react";
import { Icon, IconName, Mark } from "./icons";
import { HerdrPane, ModelSettings, Project, Session, Status, isRamLow } from "./api";
import { switchTheme } from "./theme";

export const SCREENS = ["home", "board", "pages", "history", "projects", "audit"] as const;

export type Screen = (typeof SCREENS)[number];

const TABS: { id: Screen; label: string; icon: IconName }[] = [
  { id: "home", label: "Agents", icon: "terminal" },
  { id: "board", label: "Board", icon: "board" },
  { id: "pages", label: "Pages", icon: "page" },
  { id: "history", label: "History", icon: "history" },
  { id: "audit", label: "Prompt Audit", icon: "checks" },
];

const PROJECTS_TAB_ID = "projects-tab";
const LATEST_PROJECTS = 7;
const RAM_BLOCK = 5;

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
  const used = Math.round((100 - status.ram_free_percent) / RAM_BLOCK) * RAM_BLOCK;
  return (
    <div className="side-ram">
      <span>RAM {status.ram_free_percent}% free</span>
      <div className="side-meter" data-low={isRamLow(status)} style={{ "--used": `${used}%` } as CSSProperties} />
      {roomText && <span className="subtle">{roomText}</span>}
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
  isYourTurn?: boolean;
  onSelect: (screen: Screen) => void;
}

function TabButton({ id, screen, label, icon, isSelected, count = 0, isYourTurn = false, onSelect }: TabButtonProps) {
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
      <span className="cut">{label}</span>
      {count > 0 && (
        <span className="side-count" data-turn={isYourTurn}>
          {count}
        </span>
      )}
    </button>
  );
}

type Work = Session | HerdrPane;

interface SideProps {
  screen: Screen;
  status: Status | null;
  projects: Project[] | null;
  needsCount: number;
  boardCount: number;
  needs: Work[];
  runs: Work[];
  settings: ModelSettings | null;
  onOpenNextNeed: () => void;
  onSelectScreen: (screen: Screen) => void;
  onSelectProject: (projectId: number) => void;
  onEditModel: () => void;
}

export default function Side({
  screen,
  status,
  projects,
  needsCount,
  boardCount,
  needs,
  runs,
  settings,
  onOpenNextNeed,
  onSelectScreen,
  onSelectProject,
  onEditModel,
}: SideProps) {
  const counts: Partial<Record<Screen, number>> = { home: needsCount, board: boardCount };

  return (
    <aside className="side">
      <p className="side-brand">
        <Mark isYourTurn={needsCount > 0} />
        <span>agent-taskboard</span>
      </p>
      {status && (
        <button type="button" className="side-pulse" title="Open the next agent that needs you (N)" onClick={onOpenNextNeed}>
          {needsCount > 0 ? <b>{needsCount} need you</b> : <span>Nobody waits</span>}
          <span>{runs.length} running</span>
        </button>
      )}
      <div role="tablist" aria-label="View" aria-orientation="vertical" aria-owns={PROJECTS_TAB_ID}>
        {TABS.map((tab) => (
          <TabButton
            key={tab.id}
            screen={tab.id}
            label={tab.label}
            icon={tab.icon}
            isSelected={screen === tab.id}
            count={counts[tab.id]}
            isYourTurn={tab.id === "home"}
            onSelect={onSelectScreen}
          />
        ))}
      </div>
      <p className="side-label">Projects</p>
      {(projects ?? []).slice(0, LATEST_PROJECTS).map((project) => {
        const isHere = (work: Work) => work.project_id === project.id;
        const waits = needs.filter(isHere).length;
        const works = runs.filter(isHere).length;
        return (
          <button
            key={project.id}
            type="button"
            className="side-row"
            data-testid={`project-${project.id}`}
            title={project.name}
            onClick={() => onSelectProject(project.id)}
          >
            <span className="cut">{project.name}</span>
            {waits + works > 0 && (
              <span className="side-count" data-turn={waits > 0} title={waits > 0 ? `${waits} need you` : `${works} running`}>
                {waits || works}
              </span>
            )}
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
        {status && <RamMeter status={status} />}
        {settings && (
          <button type="button" className="side-setting" title="Model of New Sessions" aria-haspopup="dialog" onClick={onEditModel}>
            <span className="cut">{getModelText(settings)}</span>
            <Icon name="sliders" />
          </button>
        )}
        <button type="button" className="side-setting" title="Light or Dark" onClick={switchTheme}>
          <span className="cut">Light or dark</span>
          <Icon name="moon" />
        </button>
      </div>
    </aside>
  );
}
