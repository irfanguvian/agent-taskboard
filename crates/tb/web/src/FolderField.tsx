import { useEffect, useRef, useState } from "react";
import { FolderMatch, getJson } from "./api";

interface FolderFieldProps {
  id: string;
  value: string;
  onValueChange: (value: string) => void;
}

const SEARCH_WAIT_MS = 150;

export default function FolderField({ id, value, onValueChange }: FolderFieldProps) {
  const [matches, setMatches] = useState<FolderMatch[]>([]);
  const [isListOpen, setIsListOpen] = useState(false);
  const latestSearch = useRef(0);

  useEffect(() => {
    const query = value.trim();
    const search = (latestSearch.current += 1);
    if (query.length < 2) {
      setMatches([]);
      return;
    }
    const timer = setTimeout(() => {
      getJson<FolderMatch[]>(`/api/folders?q=${encodeURIComponent(query)}`)
        .then((next) => search === latestSearch.current && setMatches(Array.isArray(next) ? next : []))
        .catch(() => search === latestSearch.current && setMatches([]));
    }, SEARCH_WAIT_MS);
    return () => clearTimeout(timer);
  }, [value]);

  function pickFolder(path: string) {
    onValueChange(path);
    setIsListOpen(false);
  }

  const listId = `${id}-matches`;
  const shownMatches = isListOpen ? matches.filter((match) => match.path !== value) : [];

  return (
    <div className="slash-field">
      <input
        id={id}
        role="combobox"
        aria-expanded={shownMatches.length > 0}
        aria-controls={listId}
        aria-autocomplete="list"
        placeholder="Optional · type to search from ~/"
        autoComplete="off"
        value={value}
        onChange={(event) => {
          setIsListOpen(true);
          onValueChange(event.target.value);
        }}
        onBlur={() => setTimeout(() => setIsListOpen(false), SEARCH_WAIT_MS)}
      />
      {shownMatches.length > 0 && (
        <ul id={listId} className="popmenu slash-list folder-list" role="listbox" aria-label="Folders">
          {shownMatches.map((match) => (
            <li
              key={match.path}
              role="option"
              aria-selected={false}
              className="popmenu-item slash-option folder-option"
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => pickFolder(match.path)}
            >
              <span className="folder-path">{match.path}</span>
              {match.known && <span className="trail slash-description">on the board</span>}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
