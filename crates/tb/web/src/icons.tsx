const ICON_PATHS = {
  copy: (
    <>
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </>
  ),
  check: <path d="M20 6 9 17l-5-5" />,
  plus: <path d="M5 12h14M12 5v14" />,
  pencil: (
    <>
      <path d="M21.2 5.9 18.1 2.8a1.5 1.5 0 0 0-2.1 0L3 15.8V21h5.2L21.2 8a1.5 1.5 0 0 0 0-2.1z" />
      <path d="m15 5 4 4" />
    </>
  ),
  x: <path d="M18 6 6 18M6 6l12 12" />,
  external: (
    <>
      <path d="M15 3h6v6" />
      <path d="M10 14 21 3" />
      <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
    </>
  ),
  send: (
    <>
      <path d="M14.5 21.7a.5.5 0 0 0 .9-.1l6.6-18.5a.5.5 0 0 0-.6-.6L2.3 9.1a.5.5 0 0 0-.1.9l7.9 3.2a2 2 0 0 1 1.2 1.2z" />
      <path d="m21.9 2.1-11 11" />
    </>
  ),
  search: (
    <>
      <path d="m21 21-4.3-4.3" />
      <circle cx="11" cy="11" r="8" />
    </>
  ),
  message: <path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z" />,
  play: <path d="m6 3 14 9-14 9z" />,
} as const;

export type IconName = keyof typeof ICON_PATHS;

export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      {ICON_PATHS[name]}
    </svg>
  );
}
