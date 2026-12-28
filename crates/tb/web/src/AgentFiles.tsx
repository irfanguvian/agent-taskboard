import { useEffect, useRef, useState } from "react";
import { AgentFile, getJson, sendRequest } from "./api";
import { formatMoment } from "./moments";

const LIST_ID = "agent-files";
const ASK_AGAIN_MS = 2000;

function isShownInBrowser(file: AgentFile): boolean {
  return file.kind === "md" || file.kind === "pdf";
}

function FileText({ file }: { file: AgentFile }) {
  return (
    <>
      <small>{file.kind.toUpperCase()}</small>
      <span>{file.title}</span>
      <small className="popup-file-folder">{file.folder}</small>
      <time className="num">{formatMoment(file.at)}</time>
    </>
  );
}

interface AgentFilesProps {
  query: string;
  filesVersion: number;
}

export default function AgentFiles({ query, filesVersion }: AgentFilesProps) {
  const placeRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const opening = useRef(0);
  const [files, setFiles] = useState<AgentFile[]>([]);
  const [isOpen, setIsOpen] = useState(false);
  const [openedCount, setOpenedCount] = useState(0);
  const [failure, setFailure] = useState<string | null>(null);
  const [hasLoadFailed, setHasLoadFailed] = useState(false);
  const [askedAgainCount, setAskedAgainCount] = useState(0);

  useEffect(() => {
    let isCurrent = true;
    let askAgainTimer: ReturnType<typeof setTimeout> | undefined;
    function showFiles(next: AgentFile[]) {
      if (!isCurrent) return;
      setHasLoadFailed(false);
      if (next.length === 0) {
        if (hasFocus()) placeRef.current?.closest<HTMLElement>("[role='dialog']")?.focus();
        setIsOpen(false);
        setFailure(null);
      }
      setFiles(next);
    }
    function keepFiles() {
      if (!isCurrent) return;
      setHasLoadFailed(true);
      askAgainTimer = setTimeout(() => setAskedAgainCount((count) => count + 1), ASK_AGAIN_MS);
    }
    getJson<AgentFile[]>(`/api/files/of?${query}`)
      .then(showFiles)
      .catch(keepFiles);
    return () => {
      isCurrent = false;
      clearTimeout(askAgainTimer);
    };
  }, [query, filesVersion, openedCount, askedAgainCount]);

  useEffect(() => {
    if (!isOpen) return;
    function closeFromOutside(event: MouseEvent) {
      const place = placeRef.current;
      if (!(event.target instanceof Node) || !place || place.contains(event.target)) return;
      if (!place.closest("[role='dialog']")?.contains(event.target)) event.stopPropagation();
      closeList();
    }
    function closeOnEscape(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      closeList();
    }
    document.addEventListener("mousedown", closeFromOutside, true);
    document.addEventListener("keydown", closeOnEscape, true);
    return () => {
      document.removeEventListener("mousedown", closeFromOutside, true);
      document.removeEventListener("keydown", closeOnEscape, true);
    };
  }, [isOpen]);

  function hasFocus(): boolean {
    return placeRef.current?.contains(document.activeElement) ?? false;
  }

  function openList() {
    opening.current += 1;
    setFailure(null);
    setIsOpen(true);
    setOpenedCount((count) => count + 1);
    buttonRef.current?.focus();
  }

  function closeList() {
    if (hasFocus()) buttonRef.current?.focus();
    setIsOpen(false);
    setFailure(null);
  }

  async function openOnMac(file: AgentFile) {
    const asked = opening.current;
    const error = await sendRequest(`/api/files/${file.id}/open`, "POST");
    if (asked !== opening.current) return;
    if (error === null) closeList();
    else setFailure(error);
  }

  if (files.length === 0) return null;
  return (
    <div ref={placeRef} className="popup-files">
      <button
        ref={buttonRef}
        type="button"
        className="btn"
        aria-expanded={isOpen}
        aria-controls={isOpen ? LIST_ID : undefined}
        onClick={isOpen ? closeList : openList}
      >
        Files <span className="num">{files.length}</span>
      </button>
      {isOpen && (
        <div id={LIST_ID} className="menu popup-files-list" role="group" aria-label="Files" tabIndex={-1}>
          {hasLoadFailed && (
            <p className="err" role="alert">
              The newest files did not load
            </p>
          )}
          {failure !== null && (
            <p className="err" role="alert">
              {failure}
            </p>
          )}
          <ul>
            {files.map((file) => (
              <li key={file.id}>
                {isShownInBrowser(file) ? (
                  <a
                    className="menu-item popup-file"
                    href={`/api/files/${file.id}`}
                    target="_blank"
                    rel="noopener noreferrer"
                    title={file.path}
                    onClick={closeList}
                  >
                    <FileText file={file} />
                  </a>
                ) : (
                  <button type="button" className="menu-item popup-file" title={file.path} onClick={() => openOnMac(file)}>
                    <FileText file={file} />
                  </button>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
