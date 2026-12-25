import { RepeatPlan } from "./api";
import { formatHour } from "./moments";

export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

function toMinutes(time: string): number {
  const [hour, minute] = time.split(":").map(Number);
  return hour * 60 + minute;
}

function toTime(minutes: number): string {
  return `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
}

export function formatClockTime(time: string): string {
  const minutes = toMinutes(time);
  return formatHour(Math.floor(minutes / 60), minutes % 60);
}

function joinWords(words: string[]): string {
  return words.length < 2 ? words.join("") : `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`;
}

export function nextAfter(latest: string, plan: RepeatPlan): string | null {
  const step = plan.every_hours * 60;
  if (step === 0) return null;
  const next = toMinutes(latest) + step;
  const last = toMinutes(plan.until);
  if (next <= last) return toTime(next);
  return next - last <= step / 6 ? plan.until : null;
}

function getNormalDay(plan: RepeatPlan): string[] {
  const times = [plan.from];
  for (let next = nextAfter(plan.from, plan); next !== null && next !== times.at(-1); next = nextAfter(next, plan)) times.push(next);
  return times;
}

export function isPlanned(plan: RepeatPlan): boolean {
  if (plan.from === "") return false;
  return plan.every_hours === 0 || (plan.until !== "" && toMinutes(plan.from) < toMinutes(plan.until));
}

export function getDaysText(days: boolean[]): string {
  const chosen = DAYS.filter((_, index) => days[index]);
  if (chosen.length === 7) return "every day";
  if (chosen.length === 5 && !days[5] && !days[6]) return "Monday to Friday";
  return chosen.length === 1 ? `on ${chosen[0]}` : joinWords(chosen.map((name) => name.slice(0, 3)));
}

export function getNormalDayText(plan: RepeatPlan): string {
  if (!isPlanned(plan)) return "“Until” must be later than “From”.";
  const times = getNormalDay(plan).map(formatClockTime);
  const runs = times.length > 7 ? `${times[0]} to ${times.at(-1)}, ${times.length} runs` : joinWords(times);
  return `A normal day: ${runs}, ${getDaysText(plan.days)}.`;
}
