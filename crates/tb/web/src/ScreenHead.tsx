import { ReactNode } from "react";

interface ScreenHeadProps {
  title: string;
  subtitle?: string;
  children?: ReactNode;
}

export default function ScreenHead({ title, subtitle, children }: ScreenHeadProps) {
  return (
    <header className="screen-head">
      <div>
        <h1 className="t-large-title">{title}</h1>
        {subtitle && <p className="t-footnote subtle">{subtitle}</p>}
      </div>
      {children}
    </header>
  );
}
