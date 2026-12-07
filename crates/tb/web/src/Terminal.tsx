import { useEffect, useRef } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

export default function Terminal({ sessionId }: { sessionId: number }) {
  const hostRef = useRef<HTMLDivElement>(null);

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
    const socket = new WebSocket(`${protocol}://${location.host}/api/sessions/${sessionId}/terminal`);
    socket.binaryType = "arraybuffer";
    const encoder = new TextEncoder();

    function sendSize() {
      if (socket.readyState === WebSocket.OPEN) {
        socket.send(JSON.stringify({ type: "resize", cols: term.cols, rows: term.rows }));
      }
    }

    function fitToHost() {
      try {
        fit.fit();
      } catch {
        return;
      }
    }

    socket.onopen = () => {
      fitToHost();
      sendSize();
    };
    socket.onmessage = (message) => {
      term.write(typeof message.data === "string" ? message.data : new Uint8Array(message.data));
    };
    socket.onclose = () => {
      term.write("\r\n[terminal disconnected]\r\n");
    };

    const typed = term.onData((text) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(encoder.encode(text));
    });
    const typedBinary = term.onBinary((text) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(Uint8Array.from(text, (char) => char.charCodeAt(0)));
    });
    const resized = term.onResize(sendSize);

    const observer = new ResizeObserver(fitToHost);
    observer.observe(host);
    fitToHost();

    return () => {
      observer.disconnect();
      typed.dispose();
      typedBinary.dispose();
      resized.dispose();
      socket.onopen = null;
      socket.onmessage = null;
      socket.onclose = null;
      socket.close();
      term.dispose();
    };
  }, [sessionId]);

  return <div className="terminal-host" ref={hostRef} />;
}
