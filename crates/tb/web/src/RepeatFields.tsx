import { RepeatPlan } from "./api";
import { DAYS, getNormalDayText } from "./repeat";

const STEPS = [
  { hours: 1, label: "Every hour" },
  { hours: 2, label: "Every 2 hours" },
  { hours: 3, label: "Every 3 hours" },
  { hours: 4, label: "Every 4 hours" },
  { hours: 6, label: "Every 6 hours" },
  { hours: 0, label: "Once a day" },
];

interface TimeFieldProps {
  id: string;
  label: string;
  value: string;
  onValueChange: (value: string) => void;
}

function TimeField({ id, label, value, onValueChange }: TimeFieldProps) {
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input id={id} type="time" value={value} onChange={(event) => onValueChange(event.target.value)} />
    </div>
  );
}

interface RepeatFieldsProps {
  isOn: boolean;
  plan: RepeatPlan;
  onSwitch: (isOn: boolean) => void;
  onPlanChange: (plan: RepeatPlan) => void;
}

export default function RepeatFields({ isOn, plan, onSwitch, onPlanChange }: RepeatFieldsProps) {
  const isDaily = plan.every_hours === 0;

  function toggleDay(index: number) {
    const days = plan.days.map((isChosen, other) => (other === index ? !isChosen : isChosen));
    if (days.includes(true)) onPlanChange({ ...plan, days });
  }

  return (
    <div className="repeat">
      <label className="repeat-switch">
        Repeat by Itself
        <input type="checkbox" className="switch" checked={isOn} onChange={(event) => onSwitch(event.target.checked)} />
      </label>
      {!isOn && <p className="t-footnote subtle">Off: it runs only when you press it.</p>}
      {isOn && (
        <>
          <div className="repeat-times">
            <div className="field">
              <label htmlFor="button-every">How Often</label>
              <select
                id="button-every"
                value={plan.every_hours}
                onChange={(event) => onPlanChange({ ...plan, every_hours: Number(event.target.value) })}
              >
                {STEPS.map((step) => (
                  <option key={step.hours} value={step.hours}>
                    {step.label}
                  </option>
                ))}
              </select>
            </div>
            <TimeField
              id="button-from"
              label={isDaily ? "At" : "From"}
              value={plan.from}
              onValueChange={(from) => onPlanChange({ ...plan, from })}
            />
            {!isDaily && (
              <TimeField id="button-until" label="Until" value={plan.until} onValueChange={(until) => onPlanChange({ ...plan, until })} />
            )}
          </div>
          <div className="repeat-days" role="group" aria-label="Days">
            {DAYS.map((name, index) => (
              <button
                key={name}
                type="button"
                className="filter-chip"
                aria-label={name}
                aria-pressed={plan.days[index]}
                onClick={() => toggleDay(index)}
              >
                {name.slice(0, 3)}
              </button>
            ))}
          </div>
          <p className="t-subheadline" aria-live="polite">
            {getNormalDayText(plan)}
          </p>
          <div className="repeat-rules t-footnote subtle">
            {!isDaily && <p>Press it yourself, and the count starts again from there.</p>}
            <p>Lid closed: nothing starts. Open it, and one run starts, not all the missed ones.</p>
            <p>It never runs twice at the same time, and it waits until enough RAM is free.</p>
            <p>It asks you before it pushes, merges, deploys or publishes.</p>
          </div>
        </>
      )}
    </div>
  );
}
