import { useEffect, useState } from "react";
import { Icon } from "./icons";
import { PageEntry, formatClock } from "./api";

type PageFilter = "all" | "plan" | "verdict";

const FILTERS: { id: PageFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "plan", label: "Plans" },
  { id: "verdict", label: "Verdicts" },
];

const KIND_LABELS: Record<PageEntry["kind"], string> = { plan: "Plan", verdict: "Verdict", page: "Page" };

interface PageGroup {
  name: string;
  pages: PageEntry[];
}

function groupPages(pages: PageEntry[]): PageGroup[] {
  const byName = new Map<string, PageEntry[]>();
  for (const page of [...pages].sort((first, second) => second.at - first.at)) {
    byName.set(page.group, [...(byName.get(page.group) ?? []), page]);
  }
  return [...byName]
    .map(([name, entries]) => ({ name, pages: entries }))
    .sort((first, second) => {
      const firstWaits = first.pages.some((page) => page.waiting);
      const secondWaits = second.pages.some((page) => page.waiting);
      return Number(secondWaits) - Number(firstWaits) || second.pages[0].at - first.pages[0].at;
    });
}

function isMatch(page: PageEntry, filter: PageFilter, search: string): boolean {
  if (filter !== "all" && page.kind !== filter) return false;
  return `${page.title} ${page.group} ${page.session_title ?? ""}`.toLowerCase().includes(search.trim().toLowerCase());
}

function getAnswerUrl(page: PageEntry): string | null {
  if (!page.waiting) return null;
  return page.answer_url?.startsWith("http://127.0.0.1:") ? page.answer_url : `/api/pages/${page.id.slice(1)}/open`;
}

function Preview({ page, onOpenSession }: { page: PageEntry; onOpenSession: (id: number) => void }) {
  const answerUrl = getAnswerUrl(page);
  const sessionId = page.session_id;
  return (
    <div className="pages-view">
      <div className="pages-head">
        <div className="need-text">
          <h2 className="t-headline">{page.title}</h2>
          <p className="t-footnote subtle">
            {KIND_LABELS[page.kind]} · {formatClock(page.at)}
            {page.session_title ? ` · ${page.session_title}` : ""}
          </p>
        </div>
        <div className="actions">
          {sessionId !== null && (
            <button type="button" className="btn btn-gray btn-sm" onClick={() => onOpenSession(sessionId)}>
              Go to Session
            </button>
          )}
          <a className="btn btn-gray btn-sm" href={page.url} target="_blank" rel="noopener noreferrer">
            Open Full Page
          </a>
          {answerUrl && (
            <a className="btn btn-sm" href={answerUrl} target="_blank" rel="noopener noreferrer">
              Answer
            </a>
          )}
        </div>
      </div>
      <iframe key={page.url} title="Preview" src={page.url} sandbox="allow-scripts" />
    </div>
  );
}

interface PagesProps {
  pages: PageEntry[] | null;
  failure: string | null;
  onOpenSession: (id: number) => void;
}

export default function Pages({ pages, failure, onOpenSession }: PagesProps) {
  const [filter, setFilter] = useState<PageFilter>("all");
  const [search, setSearch] = useState("");
  const [chosenId, setChosenId] = useState<string | null>(null);
  const groups = groupPages((pages ?? []).filter((page) => isMatch(page, filter, search)));
  const shownPages = groups.flatMap((group) => group.pages);
  const chosenPage = shownPages.find((page) => page.id === chosenId) ?? shownPages[0] ?? null;
  const firstId = chosenId === null ? (chosenPage?.id ?? null) : null;

  useEffect(() => {
    if (firstId !== null) setChosenId(firstId);
  }, [firstId]);

  return (
    <>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      <div className="card card-flush pages">
        <div className="pages-list">
          <div className="pages-tools">
            <div className="seg" role="group" aria-label="Page type">
              {FILTERS.map((entry) => (
                <button key={entry.id} type="button" aria-pressed={filter === entry.id} onClick={() => setFilter(entry.id)}>
                  {entry.label}
                </button>
              ))}
            </div>
            <div className="search">
              <Icon name="search" />
              <input
                type="search"
                aria-label="Search pages"
                placeholder="Search pages"
                value={search}
                onChange={(event) => setSearch(event.target.value)}
              />
            </div>
          </div>
          <div className="pages-groups">
            {groups.map((group) => (
              <section key={group.name} aria-label={group.name}>
                <p className="t-footnote subtle rail-label pages-group">
                  <span>{group.name}</span>
                  <span className="num">{group.pages.length}</span>
                </p>
                {group.pages.map((page) => (
                  <button
                    key={page.id}
                    type="button"
                    className="rail-row"
                    data-testid={`page-${page.id}`}
                    aria-current={page.id === chosenPage?.id ? "true" : undefined}
                    onClick={() => setChosenId(page.id)}
                  >
                    <span className="cell-title">{page.title}</span>
                    <span className="child-state t-footnote subtle">
                      <span>
                        {KIND_LABELS[page.kind]} · {formatClock(page.at)}
                        {page.session_title ? ` · ${page.session_title}` : ""}
                      </span>
                      {page.waiting && (
                        <span className="pill hue-peach">
                          <span>Needs You</span>
                        </span>
                      )}
                    </span>
                  </button>
                ))}
              </section>
            ))}
          </div>
        </div>
        {chosenPage ? (
          <Preview page={chosenPage} onOpenSession={onOpenSession} />
        ) : (
          <div className="empty-state">
            <p className="empty-title">No Pages</p>
            <p>{pages === null ? "The list is not loaded yet." : "Plans and verdicts show here once a session opens one."}</p>
          </div>
        )}
      </div>
    </>
  );
}
