import { useEffect, useState } from "react";
import ScreenHead from "./ScreenHead";
import { PageEntry, formatClock, getLavishLink, sendRequest } from "./api";
import { formatDay } from "./moments";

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
  return getLavishLink(page) ?? `/api/pages/${page.id.slice(1)}/open`;
}

function getPageLine(page: PageEntry): string {
  const state = page.state === "text" ? "text only" : page.kept ? "kept" : null;
  return [KIND_LABELS[page.kind], formatClock(page.at), state, page.session_title].filter(Boolean).join(" · ");
}

function getTextOnlyDay(page: PageEntry): string | null {
  if (page.goes_at == null) return null;
  const isGone = page.goes_at <= Date.now() / 1000;
  const day = formatDay(page.goes_at);
  return `text only ${isGone || day === "Today" ? "today" : `from ${day}`}`;
}

function getCountText(count: number): string {
  return count === 1 ? "1 plan or verdict" : `${count} plans and verdicts`;
}

interface PreviewProps {
  page: PageEntry;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
}

function Preview({ page, onOpenSession, onChanged }: PreviewProps) {
  const [isBusy, setIsBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const answerUrl = getAnswerUrl(page);
  const sessionId = page.session_id;
  const isKept = page.kept === true;

  async function switchKeep() {
    setIsBusy(true);
    const error = await sendRequest("/api/pages/keep", "POST", { id: page.id, keep: !isKept });
    setIsBusy(false);
    setFailure(error);
    if (error === null) onChanged();
  }

  return (
    <article className="pages-view">
      <header className="pages-view-head">
        <div className="pages-view-name">
          <h2 className="t-title">{page.title}</h2>
          <p className="subtle">{[getPageLine(page), getTextOnlyDay(page)].filter(Boolean).join(" · ")}</p>
        </div>
        <div className="pages-actions">
          {sessionId !== null && (
            <button type="button" className="btn" onClick={() => onOpenSession(sessionId)}>
              Go to Session
            </button>
          )}
          {page.state !== "text" && (
            <button type="button" className="btn" aria-pressed={isKept} disabled={isBusy} onClick={switchKeep}>
              {isKept ? "Kept" : "Keep"}
            </button>
          )}
          <a className="btn" href={page.url} target="_blank" rel="noopener noreferrer">
            Open Full Page
          </a>
          {answerUrl && (
            <a className="btn btn-primary" href={answerUrl} target="_blank" rel="noopener noreferrer">
              Answer
            </a>
          )}
        </div>
      </header>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      <iframe key={page.url} title="Preview" src={page.url} sandbox="allow-scripts" />
    </article>
  );
}

function PageRow({ page, isChosen, onChoose }: { page: PageEntry; isChosen: boolean; onChoose: (id: string) => void }) {
  const line = getPageLine(page);
  return (
    <button
      type="button"
      className="pages-row"
      data-testid={`page-${page.id}`}
      aria-current={isChosen ? "true" : undefined}
      onClick={() => onChoose(page.id)}
    >
      <span className="pages-row-title">{page.title}</span>
      <span className="subtle cut" title={line}>
        {line}
      </span>
      {page.waiting && (
        <span className="state" data-state="needs">
          Needs You
        </span>
      )}
    </button>
  );
}

interface PagesProps {
  pages: PageEntry[] | null;
  failure: string | null;
  onOpenSession: (id: number) => void;
  onChanged: () => void;
}

export default function Pages({ pages, failure, onOpenSession, onChanged }: PagesProps) {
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
      <ScreenHead
        title="Pages"
        subtitle={`${pages === null ? "Plans and verdicts" : getCountText(pages.length)}. After 7 days without use only the text stays`}
      />
      <div className="scroll">
        <div className="pad pages-pad">
          {failure !== null && (
            <p className="err" role="alert">
              {failure}
            </p>
          )}
          {pages === null && failure === null && <div className="skel" />}
          {pages?.length === 0 && <p className="empty">Plans and verdicts show here once a session opens one.</p>}
          {pages !== null && pages.length > 0 && (
            <div className="pages">
              <div className="pages-list">
                <div className="pages-tools">
                  <div className="tabs" role="group" aria-label="Page type">
                    {FILTERS.map((entry) => (
                      <button key={entry.id} type="button" aria-pressed={filter === entry.id} onClick={() => setFilter(entry.id)}>
                        {entry.label}
                      </button>
                    ))}
                  </div>
                  <input
                    type="search"
                    className="input"
                    aria-label="Search pages"
                    placeholder="Search pages"
                    value={search}
                    onChange={(event) => setSearch(event.target.value)}
                  />
                </div>
                {groups.map((group) => (
                  <section key={group.name} aria-label={group.name}>
                    <p className="pages-group">
                      <span className="cut" title={group.name}>
                        {group.name}
                      </span>
                      <span className="num">{group.pages.length}</span>
                    </p>
                    {group.pages.map((page) => (
                      <PageRow key={page.id} page={page} isChosen={page.id === chosenPage?.id} onChoose={setChosenId} />
                    ))}
                  </section>
                ))}
                {shownPages.length === 0 && (
                  <p className="empty">{search.trim() === "" ? "No page of this type yet." : "No page has these words."}</p>
                )}
              </div>
              {chosenPage && <Preview key={chosenPage.id} page={chosenPage} onOpenSession={onOpenSession} onChanged={onChanged} />}
            </div>
          )}
        </div>
      </div>
    </>
  );
}
