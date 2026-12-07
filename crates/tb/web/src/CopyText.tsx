import { useState } from "react";
import { Icon } from "./icons";

interface CopyTextProps {
  label: string;
  text: string | null;
  testId: string;
  emptyText: string;
}

export default function CopyText({ label, text, testId, emptyText }: CopyTextProps) {
  const [copied, setCopied] = useState(false);

  async function copyToClipboard() {
    if (text === null) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  }

  return (
    <div className="copy-row">
      <span className="t-footnote copy-label">{label}</span>
      {text === null ? (
        <span className="t-footnote subtle">{emptyText}</span>
      ) : (
        <>
          <code className="copy-text" data-testid={testId}>
            {text}
          </code>
          <button type="button" className="btn btn-gray btn-sm" onClick={copyToClipboard}>
            <Icon name={copied ? "check" : "copy"} />
            {copied ? "Copied" : `Copy ${label.toLowerCase()}`}
          </button>
        </>
      )}
    </div>
  );
}
