import { ReactNode } from "react";

interface ScreenHeadProps {
  title: string;
  subtitle?: string;
  testId?: string;
  children?: ReactNode;
}

export default function ScreenHead({ title, subtitle, testId, children }: ScreenHeadProps) {
  return (
    <header className="head" data-testid={testId}>
      <h1 className="t-title">{title}</h1>
      <p className="cut">{subtitle}</p>
      {children}
    </header>
  );
}
