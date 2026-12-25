import { ChangeEvent, KeyboardEvent, RefObject, useEffect, useId, useImperativeHandle, useRef, useState } from "react";
import { Skill, getJson } from "./api";

interface SlashFieldProps {
  value: string;
  onValueChange: (value: string) => void;
  repo: string;
  isMultiline?: boolean;
  opensUp?: boolean;
  id?: string;
  className?: string;
  ariaLabel?: string;
  placeholder?: string;
  rows?: number;
  autoFocus?: boolean;
  enterKeyHint?: "send";
  inputRef?: RefObject<HTMLTextAreaElement | null>;
}

interface SlashToken {
  start: number;
  end: number;
  query: string;
}

const SLASH_TOKEN = /(?:^|\s)\/([\w:.-]*)$/;

function findSlashToken(value: string, caret: number): SlashToken | null {
  const match = SLASH_TOKEN.exec(value.slice(0, caret));
  if (match === null) return null;
  return { start: caret - match[1].length - 1, end: caret, query: match[1].toLowerCase() };
}

function getSkillsUrl(repo: string): string {
  const folder = repo.trim();
  return folder.startsWith("/") ? `/api/skills?repo=${encodeURIComponent(folder)}` : "/api/skills";
}

function getMatches(skills: Skill[], query: string): Skill[] {
  const found = skills.filter((skill) => skill.name.toLowerCase().includes(query));
  const isPrefix = (skill: Skill) => skill.name.toLowerCase().startsWith(query);
  return [...found.filter(isPrefix), ...found.filter((skill) => !isPrefix(skill))];
}

export default function SlashField({
  value,
  onValueChange,
  repo,
  isMultiline = false,
  opensUp = false,
  id,
  className,
  ariaLabel,
  placeholder,
  rows,
  autoFocus,
  enterKeyHint,
  inputRef,
}: SlashFieldProps) {
  const listId = useId();
  const fieldRef = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
  useImperativeHandle<HTMLTextAreaElement | null, HTMLTextAreaElement | null>(inputRef, () => fieldRef.current);
  const [caret, setCaret] = useState(value.length);
  const [closedAt, setClosedAt] = useState<number | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const [loaded, setLoaded] = useState<{ url: string; skills: Skill[] } | null>(null);
  const [nextCaret, setNextCaret] = useState<number | null>(null);
  const skillsUrl = getSkillsUrl(repo);
  const token = findSlashToken(value, Math.min(caret, value.length));
  const isWanted = token !== null && token.start !== closedAt;
  const matches = isWanted && loaded?.url === skillsUrl ? getMatches(loaded.skills, token.query) : [];
  const isOpen = matches.length > 0;
  const activeSkill = matches[Math.min(activeIndex, matches.length - 1)];

  useEffect(() => {
    if (!isWanted || loaded?.url === skillsUrl) return;
    let isCurrent = true;
    getJson<Skill[]>(skillsUrl)
      .then((skills) => isCurrent && setLoaded({ url: skillsUrl, skills }))
      .catch(() => isCurrent && setLoaded(null));
    return () => {
      isCurrent = false;
    };
  }, [isWanted, skillsUrl, loaded?.url]);

  useEffect(() => {
    if (nextCaret === null) return;
    fieldRef.current?.setSelectionRange(nextCaret, nextCaret);
    setNextCaret(null);
  }, [nextCaret]);

  function rememberCaret(field: HTMLInputElement | HTMLTextAreaElement) {
    setCaret(field.selectionStart ?? field.value.length);
  }

  function handleChange(event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) {
    const nextValue = event.target.value;
    const nextToken = findSlashToken(nextValue, event.target.selectionStart ?? nextValue.length);
    if (nextToken === null || nextToken.start !== closedAt || nextToken.query === "") setClosedAt(null);
    setActiveIndex(0);
    rememberCaret(event.target);
    onValueChange(nextValue);
  }

  function insertSkill(skill: Skill) {
    if (token === null) return;
    const inserted = `/${skill.name} `;
    const nextValue = value.slice(0, token.start) + inserted + value.slice(token.end);
    const afterInsert = token.start + inserted.length;
    onValueChange(nextValue);
    setCaret(afterInsert);
    setNextCaret(afterInsert);
    setActiveIndex(0);
  }

  function handleKeyDown(event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) {
    if (!isOpen || token === null || event.metaKey || event.ctrlKey) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : matches.length - 1;
      setActiveIndex((Math.min(activeIndex, matches.length - 1) + step) % matches.length);
    } else if (event.key === "Enter" || event.key === "Tab") {
      event.preventDefault();
      insertSkill(activeSkill);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setClosedAt(token.start);
    }
  }

  const fieldProps = {
    ref: fieldRef,
    id,
    className,
    "aria-label": ariaLabel,
    placeholder,
    autoFocus,
    enterKeyHint,
    value,
    "aria-controls": isOpen ? listId : undefined,
    "aria-activedescendant": isOpen ? `${listId}-${Math.min(activeIndex, matches.length - 1)}` : undefined,
    onChange: handleChange,
    onKeyDown: handleKeyDown,
    onSelect: (event: { currentTarget: HTMLInputElement | HTMLTextAreaElement }) => rememberCaret(event.currentTarget),
  };

  return (
    <div className="slash-field">
      {isMultiline ? <textarea rows={rows} {...fieldProps} /> : <input {...fieldProps} />}
      {isOpen && (
        <ul id={listId} className={`popmenu slash-list${opensUp ? " slash-list-up" : ""}`} role="listbox" aria-label="Skills">
          {matches.map((skill, index) => (
            <li
              key={skill.name}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={skill === activeSkill}
              className="popmenu-item slash-option"
              onMouseDown={(event) => {
                event.preventDefault();
                insertSkill(skill);
              }}
            >
              <span data-skill-name>/{skill.name}</span>
              <span className="trail slash-description">{skill.description}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
