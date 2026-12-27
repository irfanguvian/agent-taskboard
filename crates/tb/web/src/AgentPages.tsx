import { useEffect, useState } from "react";
import { PageEntry, getJson, getLavishLink } from "./api";
import { formatMoment } from "./moments";

const ASK_AGAIN_MS = 15_000;
const LABELS: Record<PageEntry["kind"], string> = { verdict: "Verdict", plan: "Plan", page: "Latest Lavish Page" };

export default function AgentPages({ query }: { query: string }) {
  const [pages, setPages] = useState<PageEntry[]>([]);

  useEffect(() => {
    let isCurrent = true;
    function askForPages() {
      getJson<PageEntry[]>(`/api/pages/of?${query}`)
        .then((next) => isCurrent && setPages(next))
        .catch(() => undefined);
    }
    askForPages();
    const timer = setInterval(askForPages, ASK_AGAIN_MS);
    return () => {
      isCurrent = false;
      clearInterval(timer);
    };
  }, [query]);

  if (pages.length === 0) return null;
  return (
    <section className="popup-pages" aria-label="Pages">
      <h3>Pages</h3>
      <ul>
        {pages.map((page) => (
          <li key={page.id}>
            <span>{LABELS[page.kind]}</span>
            <a href={getLavishLink(page) ?? page.url} target="_blank" rel="noopener noreferrer">
              {page.title}
            </a>
            <time>{formatMoment(page.at)}</time>
          </li>
        ))}
      </ul>
    </section>
  );
}
