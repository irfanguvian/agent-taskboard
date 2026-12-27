import { useEffect, useRef } from "react";

const TYPING_PLACES = "input, textarea, select, .terminal-host";

export default function useKeys(actions: Record<string, () => void>) {
  const latest = useRef(actions);
  latest.current = actions;

  useEffect(() => {
    function handleKey(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.target instanceof Element && event.target.closest(TYPING_PLACES)) return;
      const action = latest.current[event.key];
      if (action === undefined) return;
      event.preventDefault();
      action();
    }
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, []);
}
