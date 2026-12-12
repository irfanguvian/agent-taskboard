import { FormEvent, KeyboardEvent, useEffect, useRef, useState } from "react";
import { getStatusPill } from "./Board";
import { Icon } from "./icons";
import { FirstMateInfo, MateUpdate, formatTime, sendRequest } from "./api";

interface MatePopupProps {
  firstMate: FirstMateInfo | null;
  onSent: () => void;
}

function getAuthor(update: MateUpdate): "you" | "mate" {
  return update.author ?? "mate";
}

export default function MatePopup({ firstMate, onSent }: MatePopupProps) {
  const [isOpen, setIsOpen] = useState(false);
  const [openedAt, setOpenedAt] = useState(0);
  const [question, setQuestion] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const chatRef = useRef<HTMLOListElement>(null);
  const updates = firstMate?.updates ?? [];
  const session = firstMate?.session ?? null;
  const newestUpdate = updates[0];
  const hasNewMessage =
    !isOpen && newestUpdate !== undefined && getAuthor(newestUpdate) === "mate" && newestUpdate.at > openedAt;
  const statePill = session === null ? null : getStatusPill(session, undefined);
  const messages = [...updates].reverse();

  useEffect(() => {
    const chat = chatRef.current;
    if (chat) chat.scrollTop = chat.scrollHeight;
  }, [isOpen, messages.length]);

  function rememberOpenedAt() {
    setOpenedAt(Date.now() / 1000);
  }

  function openPopup() {
    rememberOpenedAt();
    setIsOpen(true);
  }

  function closePopup() {
    rememberOpenedAt();
    setIsOpen(false);
    buttonRef.current?.focus();
  }

  function closeOnEscape(event: KeyboardEvent) {
    if (event.key === "Escape") closePopup();
  }

  async function askQuestion(event: FormEvent) {
    event.preventDefault();
    const text = question.trim();
    if (text === "") return;
    setBusy(true);
    const error = await sendRequest("/api/firstmate/message", "POST", { text });
    setBusy(false);
    setFailure(error);
    if (error === null) {
      setQuestion("");
      onSent();
    }
  }

  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className="btn mate-fab"
        aria-label="Ask about sessions"
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        onClick={isOpen ? closePopup : openPopup}
      >
        <Icon name="message" />
        {hasNewMessage && <span className="dot mate-dot" data-testid="mate-dot" />}
      </button>

      {isOpen && (
        <div className="popmenu mate-popup" role="dialog" aria-label="Ask" tabIndex={-1} onKeyDown={closeOnEscape}>
          <div className="mate-popup-head">
            <h2 className="t-headline">Ask about sessions</h2>
            <span className={`pill ${statePill?.hue ?? "hue-gray"}`}>
              <span>{statePill?.label ?? "Off"}</span>
            </span>
            <button type="button" className="icon-btn" aria-label="Close" onClick={closePopup}>
              <Icon name="x" />
            </button>
          </div>

          {messages.length === 0 ? (
            <p className="t-footnote subtle mate-empty">Ask what is running, waiting or done.</p>
          ) : (
            <ol className="mate-chat" ref={chatRef}>
              {messages.map((update, index) => (
                <li
                  key={`${index}-${update.at}`}
                  className="mate-message"
                  data-testid="mate-message"
                  data-author={getAuthor(update)}
                >
                  <span>{update.text}</span>
                  <span className="t-caption subtle">
                    {getAuthor(update) === "you" ? `Sent · ${formatTime(update.at)}` : formatTime(update.at)}
                  </span>
                </li>
              ))}
            </ol>
          )}

          {session?.state === "working" && <p className="t-footnote subtle">Thinking…</p>}
          {failure !== null && (
            <p className="err" role="alert">
              {failure}
            </p>
          )}

          <form className="inline-form send-form" onSubmit={askQuestion}>
            <input
              className="input"
              aria-label="Question"
              placeholder="Ask about sessions…"
              autoFocus
              value={question}
              onChange={(event) => setQuestion(event.target.value)}
            />
            <button type="submit" className="btn btn-tinted" disabled={busy || question.trim() === ""}>
              <Icon name="send" />
              Ask
            </button>
          </form>
        </div>
      )}
    </>
  );
}
