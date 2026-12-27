import { useEffect, useRef } from "react";
import { ITerminalOptions, Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type TerminalProps = { sessionId: number; pane?: undefined } | { pane: string; sessionId?: undefined };

function getTerminalPath({ sessionId, pane }: TerminalProps): string {
  return pane === undefined ? `/api/sessions/${sessionId}/terminal` : `/api/herdr/terminal?pane=${encodeURIComponent(pane)}`;
}

const LEAST_CONTRAST_ON_LIGHT = 4.5;

function isLight(color: string): boolean {
  return Number(/\d+/.exec(color)?.[0] ?? 0) > 127;
}

function getLook(host: HTMLElement): Pick<ITerminalOptions, "theme" | "minimumContrastRatio"> {
  const { backgroundColor, color } = getComputedStyle(host);
  return {
    theme: { background: backgroundColor, foreground: color, cursor: color, cursorAccent: backgroundColor },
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

export default function Terminal(props: TerminalProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const terminalPath = getTerminalPath(props);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const term = new XTerm({
      cursorBlink: true,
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

    const observer = new ResizeObserver(showTerminal);
    observer.observe(host);
    showTerminal();

    return () => {
      observer.disconnect();
      stopFollowing();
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

  return <div className="terminal-host" ref={hostRef} />;
}
