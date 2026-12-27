import ScreenHead from "./ScreenHead";
import { Project } from "./api";
import { formatDay, getMonthStart } from "./moments";

interface ProjectNowProps {
  waits: number;
  runs: number;
}

function ProjectNow({ waits, runs }: ProjectNowProps) {
  const state = waits > 0 ? "needs" : runs > 0 ? "working" : undefined;
  return (
    <span className="state" data-state={state}>
      {waits > 0 ? "Needs You" : runs > 0 ? `${runs} Running` : "Quiet"}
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
    <>
      <ScreenHead title="Projects" subtitle={`Every folder you used with Claude since ${getMonthStart()}`} />
      <div className="scroll">
        <div className="pad">
          {isFailed && (
            <p className="err" role="alert">
              Couldn’t load the projects.
            </p>
          )}
          {projects === null && !isFailed && <div className="skel" />}
          {projects?.length === 0 && <p className="empty">A folder shows here once you use Claude in it.</p>}
          {projects !== null && projects.length > 0 && (
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Project</th>
                  <th scope="col">Now</th>
                  <th scope="col">Last Used</th>
                  <th scope="col" className="num table-wide">
                    Prompts This Month
                  </th>
                  {hasRules && (
                    <th scope="col" className="table-wide">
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
                      <td>
                        <b>{project.name}</b>
                        <span className="table-folder mono" aria-hidden="true">
                          {project.folder}
                        </span>
                      </td>
                      <td>
                        <ProjectNow waits={needs.filter(isHere).length} runs={runs.filter(isHere).length} />
                      </td>
                      <td>{project.last_used_at === null ? "Not yet" : formatDay(project.last_used_at)}</td>
                      <td className="num table-wide">{project.prompts_this_month}</td>
                      {hasRules && <td className="muted table-wide">{project.rules ?? "None"}</td>}
                      <td>
                        <button type="button" className="btn" onClick={() => onRunHere(project.id)}>
                          Run Here
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>
      </div>
    </>
  );
}
