import { useEffect, useRef } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type TerminalProps = { sessionId: number; pane?: undefined } | { pane: string; sessionId?: undefined };

function getTerminalPath({ sessionId, pane }: TerminalProps): string {
  return pane === undefined ? `/api/sessions/${sessionId}/terminal` : `/api/herdr/terminal?pane=${encodeURIComponent(pane)}`;
}

export default function Terminal(props: TerminalProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const terminalPath = getTerminalPath(props);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const hostStyle = getComputedStyle(host);
    const term = new XTerm({
      cursorBlink: true,
      fontSize: 13,
      fontFamily: hostStyle.getPropertyValue("--mono"),
      theme: { background: hostStyle.backgroundColor, foreground: hostStyle.color, cursor: hostStyle.color },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);

    const protocol = location.protocol === "https:" ? "wss" : "ws";
    let socket: WebSocket | null = null;
    const encoder = new TextEncoder();

    let sentSize = "";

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
      if (isHidden()) return;
      socket ??= connect();
      fitToHost();
    }

    const typed = term.onData((text) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(encoder.encode(text));
    });
    const typedBinary = term.onBinary((text) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(Uint8Array.from(text, (char) => char.charCodeAt(0)));
    });
    const resized = term.onResize(sendSize);

    const observer = new ResizeObserver(showTerminal);
    observer.observe(host);
    showTerminal();

    return () => {
      observer.disconnect();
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
