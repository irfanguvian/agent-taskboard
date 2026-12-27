import WarmTerminal from "./WarmTerminal";
import { Session } from "./api";

export default function SessionTerminal({ session }: { session: Session }) {
  if (session.closed) {
    return (
      <pre className="popup-screen" data-testid="last-screen">
        {session.last_screen ?? "No saved screen."}
      </pre>
    );
  }
  const isBeforeStart = session.run_state === "starting" || session.run_state === "not_started";
  if (session.agent_name && !isBeforeStart) return <WarmTerminal key={session.id} sessionId={session.id} />;
  return <p className="popup-screen subtle">The live terminal shows here once the session starts.</p>;
}
