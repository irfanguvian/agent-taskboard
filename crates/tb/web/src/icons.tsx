const ICON_PATHS = {
  terminal: "m4 17 6-6-6-6M12 19h8",
  board: "M4 4h4v13H4zM10 4h4v8h-4zM16 4h4v16h-4z",
  page: "M6 2h9l5 5v15H6zM15 2v5h5M9 13h8M9 17h5",
  history: "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l4 2",
  checks: "m3 17 2 2 4-4M3 7l2 2 4-4M13 6h8M13 12h8M13 18h8",
  folder: "M3 5h6l2 3h10v12H3z",
  sliders: "M21 5h-8M9 5H3M21 12h-4M13 12H3M21 19h-10M7 19H3M13 3v4M17 10v4M7 17v4",
  moon: "M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5z",
  plus: "M12 5v14M5 12h14",
  x: "M18 6 6 18M6 6l12 12",
  check: "M20 6 9 17l-5-5",
  more: "M4 12h2.5M10.75 12h2.5M17.5 12h2.5",
  external: "M15 3h6v6M10 14 21 3M18 13v8H3V6h8",
  copy: "M8 8h13v13H8zM16 8V3H3v13h5",
} as const;

export type IconName = keyof typeof ICON_PATHS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={ICON_PATHS[name]} />
    </svg>
  );
}

export type Look = "needs" | "working" | "ready" | "failed" | "queued" | "paused" | "stopped" | "asleep" | "idle";

export const LOOK_LABELS: Record<Look, string> = {
  needs: "Needs You",
  working: "Working",
  ready: "Ready to Read",
  failed: "Failed",
  queued: "Queued",
  paused: "Paused",
  stopped: "Stopped",
  asleep: "Asleep",
  idle: "Idle",
};

const WORKING_BARS = [
  [10, 5, 8],
  [6, 10, 5],
  [8, 6, 10],
];

function getBlock(x: number, y: number, width: number, height: number): string {
  return `M${x} ${y}h${width}v${height}h${-width}z`;
}

function getBars(heights: number[], y: number): string {
  return heights.map((height, index) => getBlock(2 + index * 4.5, y, 3, height)).join("");
}

const FLAT_LINE = getBlock(2, 11, 12, 2.4);

const LOOK_PATHS: Record<Exclude<Look, "working">, string> = {
  needs: "M2 2.5h12v8.6H8.6L5.2 14v-2.9H2z",
  ready: "m2.8 8.4 3.4 3.4 7-7.4",
  failed: "m3.5 3.5 9 9m0-9-9 9",
  queued: getBars([3, 3, 3], 6.5),
  paused: getBlock(3.5, 3, 3, 10) + getBlock(9.5, 3, 3, 10),
  stopped: getBlock(3.5, 3.5, 9, 9),
  asleep: FLAT_LINE,
  idle: FLAT_LINE,
};

interface GlyphProps {
  look: Look;
  lastStepAt?: number | null;
}

export function Glyph({ look, lastStepAt }: GlyphProps) {
  const path = look === "working" ? getBars(WORKING_BARS[Math.floor(lastStepAt ?? 0) % WORKING_BARS.length], 3) : LOOK_PATHS[look];
  return (
    <svg className="glyph" viewBox="0 0 16 16" data-look={look} role="img" aria-label={LOOK_LABELS[look]}>
      <path d={path} />
    </svg>
  );
}

export function Mark({ isYourTurn }: { isYourTurn: boolean }) {
  return (
    <svg className="mark" viewBox="0 0 24 24" aria-hidden="true" data-turn={isYourTurn}>
      <rect x="3" y="4" width="5" height="14" rx="1.4" />
      <rect x="9.5" y="4" width="5" height="8" rx="1.4" />
      <rect x="16" y="4" width="5" height="11" rx="1.4" />
    </svg>
  );
}
