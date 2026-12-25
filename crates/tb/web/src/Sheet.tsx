import { KeyboardEvent, ReactNode, useEffect, useRef, useState } from "react";

interface SheetProps {
  label?: string;
  labelledBy?: string;
  testId?: string;
  isBottom?: boolean;
  isWide?: boolean;
  onClose: () => void;
  children: ReactNode;
}

const FOCUSABLE = "a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled)";

export default function Sheet({ label, labelledBy, testId, isBottom = false, isWide = false, onClose, children }: SheetProps) {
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
    const sheet = sheetRef.current;
    if (sheet && document.activeElement === document.body) sheet.focus();
  }, [label]);

  function trapTab(event: KeyboardEvent) {
    const sheet = sheetRef.current;
    if (!sheet) return;
    const focusable = [...sheet.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((element) => !element.closest("[hidden]"));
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

  function handleKeyDown(event: KeyboardEvent) {
    if ((event.target as HTMLElement).closest(".terminal-host")) return;
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    }
    if (event.key === "Tab") trapTab(event);
  }

  return (
    <div
      className={`scrim open${isBottom ? " scrim-bottom" : ""}`}
      data-testid="sheet-scrim"
      onKeyDown={handleKeyDown}
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div
        ref={sheetRef}
        className={`sheet${isBottom ? " sheet-bottom" : ""}${isWide ? " sheet-wide" : ""}`}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        aria-labelledby={labelledBy}
        data-testid={testId}
        tabIndex={-1}
      >
        {children}
      </div>
    </div>
  );
}
