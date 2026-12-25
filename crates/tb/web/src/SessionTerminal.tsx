import Terminal from "./Terminal";
import { Session } from "./api";

export default function SessionTerminal({ session }: { session: Session }) {
  if (session.closed) {
    return (
      <pre className="last-screen" data-testid="last-screen">
        {session.last_screen ?? "No saved screen."}
      </pre>
    );
  }
  const isBeforeStart = session.run_state === "starting" || session.run_state === "not_started";
  if (session.agent_name && !isBeforeStart) return <Terminal key={session.id} sessionId={session.id} />;
  return <p className="subtle">The live terminal shows here once the session starts.</p>;
}
