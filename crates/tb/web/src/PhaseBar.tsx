import { Phase } from "./api";

const STEPS: Phase[] = ["planning", "working", "reviewing", "final"];

interface PhaseBarProps {
  worker: { phase: Phase; waiting: boolean };
}

export function getStepState(phase: Phase, step: Phase, isWaiting: boolean): string {
  const current = phase === "done" ? STEPS.length : STEPS.indexOf(phase);
  const index = STEPS.indexOf(step);
  if (index < current) return "passed";
  if (index > current) return "ahead";
  if (isWaiting) return "waiting";
  return step === "final" ? "final" : "current";
}

export default function PhaseBar({ worker }: PhaseBarProps) {
  return (
    <span className="phase-bar" aria-hidden="true">
      {STEPS.map((step) => (
        <i key={step} data-step={getStepState(worker.phase, step, worker.waiting)} />
      ))}
    </span>
  );
}
