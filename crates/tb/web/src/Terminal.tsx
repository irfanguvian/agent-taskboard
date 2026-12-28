import { useEffect, useRef, useState } from "react";
import { ITerminalOptions, Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type TerminalProps = { sessionId: number; pane?: undefined } | { pane: string; sessionId?: undefined };

function getTerminalPath({ sessionId, pane }: TerminalProps): string {
  return pane === undefined ? `/api/sessions/${sessionId}/terminal` : `/api/herdr/terminal?pane=${encodeURIComponent(pane)}`;
}

const LEAST_CONTRAST_ON_LIGHT = 4.5;
const COPIED_MS = 2000;

function isLight(color: string): boolean {
  return Number(/\d+/.exec(color)?.[0] ?? 0) > 127;
}

function getLook(host: HTMLElement): Pick<ITerminalOptions, "theme" | "minimumContrastRatio"> {
  const { backgroundColor, color } = getComputedStyle(host);
  return {
    theme: {
      background: backgroundColor,
      foreground: color,
      cursor: color,
      cursorAccent: backgroundColor,
      selectionBackground: color.replace(/^rgb\((.+)\)$/, "rgba($1, 0.25)"),
    },
    minimumContrastRatio: isLight(backgroundColor) ? LEAST_CONTRAST_ON_LIGHT : 1,
  };
}

function followTheme(change: () => void): () => void {
  const system = window.matchMedia?.("(prefers-color-scheme: dark)");
  const chosen = new MutationObserver(change);
  chosen.observe(document.documentElement, { attributeFilter: ["data-theme"] });
  system?.addEventListener("change", change);
  return () => {
    chosen.disconnect();
    system?.removeEventListener("change", change);
  };
}

function forceSelection(event: MouseEvent) {
  const key = navigator.platform.startsWith("Mac") ? "altKey" : "shiftKey";
  Object.defineProperty(event, key, { value: true });
}

function getSelectedText(term: XTerm): string {
  return term.getSelection().replace(/[^\S\n]+$/gm, "");
}

function followSelection(host: HTMLElement, term: XTerm, onCopied: () => void): () => void {
  let isReplaying = false;
  let isForced = false;

  function sendClick({ clientX, clientY }: MouseEvent) {
    isReplaying = true;
    for (const type of ["mousedown", "mouseup"]) {
      term.element?.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY }));
    }
    isReplaying = false;
  }

  async function finishSelection(event: MouseEvent) {
    if (event.button !== 0) return;
    window.removeEventListener("mouseup", finishSelection);
    const text = getSelectedText(term);
    if (text.trim() === "") {
      if (isForced) sendClick(event);
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return;
    }
    term.clearSelection();
    onCopied();
  }

  function startSelection(event: MouseEvent) {
    if (isReplaying || event.button !== 0) return;
    isForced = term.modes.mouseTrackingMode !== "none";
    if (isForced) forceSelection(event);
    window.addEventListener("mouseup", finishSelection);
  }

  host.addEventListener("mousedown", startSelection, true);
  return () => {
    host.removeEventListener("mousedown", startSelection, true);
    window.removeEventListener("mouseup", finishSelection);
  };
}

export default function Terminal(props: TerminalProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const terminalPath = getTerminalPath(props);
  const [copied, setCopied] = useState<object | null>(null);

  useEffect(() => {
    if (copied === null) return;
    const timer = setTimeout(() => setCopied(null), COPIED_MS);
    return () => clearTimeout(timer);
  }, [copied]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const term = new XTerm({
      cursorBlink: true,
      macOptionClickForcesSelection: true,
      fontSize: 13,
      fontFamily: getComputedStyle(host).getPropertyValue("--mono"),
      ...getLook(host),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);

    const protocol = location.protocol === "https:" ? "wss" : "ws";
    let socket: WebSocket | null = null;
    const encoder = new TextEncoder();

    let sentSize = "";
    let isShown = false;

    function isHidden() {
      return host === null || host.clientWidth === 0 || host.clientHeight === 0;
    }

    function sendSize() {
      const size = `${term.cols}x${term.rows}`;
      if (socket?.readyState === WebSocket.OPEN && !isHidden() && size !== sentSize) {
        sentSize = size;
        socket.send(JSON.stringify({ type: "resize", cols: term.cols, rows: term.rows }));
      }
    }

    function fitToHost() {
      if (isHidden()) return;
      try {
        fit.fit();
      } catch {
        return;
      }
      sendSize();
    }

    function connect(): WebSocket {
      const opened = new WebSocket(`${protocol}://${location.host}${terminalPath}`);
      opened.binaryType = "arraybuffer";
      opened.onopen = fitToHost;
      opened.onmessage = (message) => {
        term.write(typeof message.data === "string" ? message.data : new Uint8Array(message.data));
      };
      opened.onclose = () => {
        term.write("\r\n[terminal disconnected]\r\n");
      };
      return opened;
    }

    function showTerminal() {
      const wasShown = isShown;
      isShown = !isHidden();
      if (!isShown) return;
      socket ??= connect();
      fitToHost();
      if (!wasShown) host?.querySelector("textarea")?.focus({ preventScroll: true });
    }

    const typed = term.onData((text) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(encoder.encode(text));
    });
    const typedBinary = term.onBinary((text) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(Uint8Array.from(text, (char) => char.charCodeAt(0)));
    });
    const resized = term.onResize(sendSize);

    const stopFollowing = followTheme(() => {
      term.options = getLook(host);
    });

    const stopSelecting = followSelection(host, term, () => setCopied({}));

    const observer = new ResizeObserver(showTerminal);
    observer.observe(host);
    showTerminal();

    return () => {
      observer.disconnect();
      stopFollowing();
      stopSelecting();
      typed.dispose();
      typedBinary.dispose();
      resized.dispose();
      if (socket !== null) {
        socket.onopen = null;
        socket.onmessage = null;
        socket.onclose = null;
        socket.close();
      }
      term.dispose();
    };
  }, [terminalPath]);

  return (
    <>
      <div className="terminal-host" ref={hostRef} />
      {copied !== null && (
        <div className="toast" role="status">
          Copied
        </div>
      )}
    </>
  );
}
