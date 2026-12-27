import { ComponentProps, useEffect, useState } from "react";
import type Terminal from "./Terminal";

type TerminalComponent = typeof Terminal;

let loaded: TerminalComponent | null = null;
let loading: Promise<void> | null = null;

export function warmTerminal(): Promise<void> {
  loading ??= import("./Terminal").then((module) => {
    loaded = module.default;
  });
  return loading;
}

export default function WarmTerminal(props: ComponentProps<TerminalComponent>) {
  const [isLoaded, setIsLoaded] = useState(loaded !== null);

  useEffect(() => {
    if (!isLoaded) warmTerminal().then(() => setIsLoaded(true));
  }, [isLoaded]);

  const Loaded = loaded;
  return Loaded === null ? <div className="terminal-host" /> : <Loaded {...props} />;
}
