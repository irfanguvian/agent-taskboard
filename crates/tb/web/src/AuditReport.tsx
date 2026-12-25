import { ReactNode, useEffect, useState } from "react";
import { getJson } from "./api";

const CODE_BLOCK = /^[ \t]*```[^\n]*\n([\s\S]*?)^[ \t]*```[ \t]*$/m;
const MARKED = /(\*\*[^*\n]+\*\*|`[^`\n]+`|^#{1,6} .+$)/m;

function getMarkedText(block: string): ReactNode[] {
  return block.split(MARKED).map((part, index) => {
    if (index % 2 === 0) return part;
    if (part.startsWith("`")) return <code key={index}>{part.slice(1, -1)}</code>;
    return <b key={index}>{part.replace(/^#+ |\*\*|`/g, "")}</b>;
  });
}

function getBlocks(text: string, place: number): ReactNode[] {
  return text
    .split(/\n\s*\n/)
    .map((block) => block.replace(/^\n+|\s+$/g, ""))
    .filter((block) => block !== "")
    .map((block, index) => (/^-{3,}$/.test(block) ? <hr key={`${place}-${index}`} /> : <p key={`${place}-${index}`}>{getMarkedText(block)}</p>));
}

export default function AuditReport({ sessionId }: { sessionId: number }) {
  const [text, setText] = useState<string | null>(null);
  const [isFailed, setIsFailed] = useState(false);

  useEffect(() => {
    let isLatest = true;
    getJson<{ text: string | null }>(`/api/sessions/${sessionId}/report`)
      .then((report) => isLatest && setText(report.text))
      .catch(() => isLatest && setIsFailed(true));
    return () => {
      isLatest = false;
    };
  }, [sessionId]);

  return (
    <div className="card">
      <h3 className="t-footnote subtle">The report</h3>
      {isFailed && <p className="err">Couldn’t load the report. The terminal has it too.</p>}
      {text === null && !isFailed && <p className="subtle">Loading…</p>}
      {text !== null && (
        <div className="report-text" data-testid="report">
          {text.split(CODE_BLOCK).map((part, index) => (index % 2 === 1 ? <pre key={index}>{part}</pre> : getBlocks(part, index)))}
        </div>
      )}
    </div>
  );
}
