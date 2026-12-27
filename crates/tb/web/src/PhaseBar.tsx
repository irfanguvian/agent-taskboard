import { Phase, STEPS } from "./api";

interface PhaseBarProps {
  worker: { phase: Phase; waiting: boolean };
}

export function getStepState(phase: Phase, step: Phase, isWaiting: boolean): string {
  const steps: Phase[] = STEPS.slice(1);
  const current = phase === "done" ? steps.length : steps.indexOf(phase);
  const index = steps.indexOf(step);
  if (index < current) return "passed";
  if (index > current) return "ahead";
  if (isWaiting) return "waiting";
  return step === "final" ? "final" : "current";
}

export default function PhaseBar({ worker }: PhaseBarProps) {
  return (
    <span className="steps" aria-hidden="true">
      {STEPS.slice(1).map((step) => (
        <i key={step} data-step={getStepState(worker.phase, step, worker.waiting)} />
      ))}
    </span>
  );
}
