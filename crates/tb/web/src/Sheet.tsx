import { KeyboardEvent, ReactNode, SyntheticEvent, useEffect, useRef, useState } from "react";

interface SheetProps {
  label?: string;
  labelledBy?: string;
  testId?: string;
  isBottom?: boolean;
  parts?: "row" | "side";
  onClose: () => void;
  children: ReactNode;
}

const FOCUSABLE = "a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled)";
const MODIFIER_KEYS = ["Shift", "Control", "Alt", "Meta", "CapsLock", "Fn"];

function getTerminalHost(event: SyntheticEvent): HTMLElement | null {
  return (event.target as HTMLElement).closest<HTMLElement>(".terminal-host");
}

function markTyped(host: HTMLElement | null) {
  if (host !== null) host.dataset.typed = "true";
}

function isReachable(element: HTMLElement): boolean {
  return !element.closest("[hidden]") && (element.checkVisibility?.() ?? true);
}

export default function Sheet({ label, labelledBy, testId, isBottom = false, parts, onClose, children }: SheetProps) {
  const sheetRef = useRef<HTMLDivElement>(null);
  const [opener] = useState(() => document.activeElement);

  useEffect(() => {
    const sheet = sheetRef.current;
    if (sheet && !sheet.contains(document.activeElement)) sheet.focus();
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [opener]);

  useEffect(() => {
    if (document.activeElement === document.body) sheetRef.current?.focus();
  });

  function trapTab(event: KeyboardEvent) {
    const sheet = sheetRef.current;
    if (!sheet) return;
    const focusable = [...sheet.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(isReachable);
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    if (event.shiftKey && (active === first || active === sheet)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    }
  }

  function handleTerminalKey(event: KeyboardEvent) {
    const host = getTerminalHost(event);
    if (host === null) return;
    if (event.key === "Escape" && (event.shiftKey || host.dataset.typed === undefined)) {
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    if (!event.metaKey && !MODIFIER_KEYS.includes(event.key)) markTyped(host);
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (getTerminalHost(event) !== null) return;
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    }
    if (event.key === "Tab") trapTab(event);
  }

  return (
    <div
      className={isBottom ? "scrim popup-scrim" : "scrim"}
      data-testid="sheet-scrim"
      onKeyDownCapture={handleTerminalKey}
      onKeyDown={handleKeyDown}
      onMouseDownCapture={(event) => markTyped(getTerminalHost(event))}
      onPasteCapture={(event) => markTyped(getTerminalHost(event))}
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div
        ref={sheetRef}
        className={isBottom ? "popup" : "sheet"}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        aria-labelledby={labelledBy}
        data-testid={testId}
        data-parts={parts}
        tabIndex={-1}
      >
        {children}
      </div>
    </div>
  );
}
