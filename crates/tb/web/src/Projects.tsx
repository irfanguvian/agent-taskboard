import ScreenHead from "./ScreenHead";
import { Project } from "./api";
import { formatDay, getMonthStart } from "./moments";

interface ProjectNowProps {
  waits: number;
  runs: number;
}

function ProjectNow({ waits, runs }: ProjectNowProps) {
  if (waits + runs === 0) return <span className="subtle">Quiet</span>;
  return (
    <span className={`pill ${waits > 0 ? "hue-peach" : "hue-mint"}`}>
      <span>{waits > 0 ? "Needs You" : `${runs} Running`}</span>
    </span>
  );
}

interface ProjectWork {
  project_id?: number | null;
}

interface ProjectsProps {
  projects: Project[] | null;
  isFailed: boolean;
  needs: ProjectWork[];
  runs: ProjectWork[];
  onRunHere: (projectId: number) => void;
}

export default function Projects({ projects, isFailed, needs, runs, onRunHere }: ProjectsProps) {
  const hasRules = projects?.some((project) => project.rules !== undefined) ?? false;

  return (
    <div className="screen">
      <ScreenHead title="Projects" subtitle={`Every folder you used with Claude since ${getMonthStart()}`} />
      {isFailed && (
        <p className="err" role="alert">
          Couldn’t load the projects.
        </p>
      )}
      {projects === null && !isFailed && <div className="skel part-skel" />}
      {projects?.length === 0 && (
        <div className="card empty-state">
          <p className="empty-title">No Projects Yet</p>
          <p>A folder shows here once you use Claude in it.</p>
        </div>
      )}
      {projects !== null && projects.length > 0 && (
        <div className="card card-flush table-scroll">
          <table className="table project-table">
            <thead>
              <tr>
                <th scope="col">Project</th>
                <th scope="col">Now</th>
                <th scope="col">Last Used</th>
                <th scope="col" className="num wide-only">
                  Prompts This Month
                </th>
                {hasRules && (
                  <th scope="col" className="wide-only">
                    Rules
                  </th>
                )}
                <th scope="col">
                  <span className="sr-only">Start</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {projects.map((project) => {
                const isHere = (work: ProjectWork) => work.project_id === project.id;
                return (
                  <tr key={project.id}>
                    <td className="cell-title">{project.name}</td>
                    <td>
                      <ProjectNow waits={needs.filter(isHere).length} runs={runs.filter(isHere).length} />
                    </td>
                    <td>{project.last_used_at === null ? "Not yet" : formatDay(project.last_used_at)}</td>
                    <td className="num wide-only">{project.prompts_this_month}</td>
                    {hasRules && <td className="subtle wide-only">{project.rules ?? "None"}</td>}
                    <td>
                      <button type="button" className="btn btn-tinted btn-sm" onClick={() => onRunHere(project.id)}>
                        Run Here
                      </button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
