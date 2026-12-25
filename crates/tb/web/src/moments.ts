function toDate(seconds: number): Date {
  return new Date(seconds * 1000);
}

function getDaysAhead(date: Date): number {
  const start = new Date();
  const midnight = (day: Date) => Date.UTC(day.getFullYear(), day.getMonth(), day.getDate());
  return Math.round((midnight(date) - midnight(start)) / 86_400_000);
}

export function formatHour(hour: number, minute: number): string {
  const minutes = minute === 0 ? "" : `:${String(minute).padStart(2, "0")}`;
  return `${hour % 12 || 12}${minutes} ${hour < 12 ? "AM" : "PM"}`;
}

function getHour(date: Date): string {
  return formatHour(date.getHours(), date.getMinutes());
}

export function formatDay(seconds: number): string {
  const date = toDate(seconds);
  const ahead = getDaysAhead(date);
  if (ahead === 0) return "Today";
  if (ahead === -1) return "Yesterday";
  return date.toLocaleDateString("en-GB", { day: "numeric", month: "short" });
}

export function formatDayAndHour(seconds: number): string {
  const day = formatDay(seconds);
  return day === "Today" || day === "Yesterday" ? `${day} ${getHour(toDate(seconds))}` : day;
}

export function formatMoment(seconds: number): string {
  return formatDayAndHour(seconds).replace("Today ", "");
}

export function formatNextRun(seconds: number): string {
  const date = toDate(seconds);
  const ahead = getDaysAhead(date);
  if (ahead === 0) return getHour(date);
  const day = ahead === 1 ? "tomorrow" : date.toLocaleDateString("en-GB", { weekday: "long" });
  return `${day} ${getHour(date)}`;
}

export function formatNow(): string {
  const now = new Date();
  const day = now.toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" }).replace(",", "");
  return `${day}, ${getHour(now)}`;
}

export function getMonthStart(): string {
  const start = new Date();
  start.setDate(start.getDate() - 30);
  return start.toLocaleDateString("en-GB", { day: "numeric", month: "long" });
}

export function isDue(due: string | null): boolean {
  if (due === null) return true;
  const now = new Date();
  const today = [now.getFullYear(), String(now.getMonth() + 1).padStart(2, "0"), String(now.getDate()).padStart(2, "0")].join("-");
  return due.slice(0, 10) <= today;
}
