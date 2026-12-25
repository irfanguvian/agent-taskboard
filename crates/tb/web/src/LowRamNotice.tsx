import { useEffect, useRef } from "react";
import { LowRam } from "./api";

function getAppText({ apps }: LowRam): string {
  if (apps.length === 0) return "Close old tabs, or start it anyway.";
  const { name, mb } = apps[0];
  const size = mb >= 900 ? `${Math.round((mb / 1024) * 10) / 10} GB` : `${mb} MB`;
  return `Close ${name} to free about ${size}, or start it anyway.`;
}

interface LowRamNoticeProps {
  lowRam: LowRam;
  onLater: () => void;
  onStartAnyway: () => void;
}

export default function LowRamNotice({ lowRam, onLater, onStartAnyway }: LowRamNoticeProps) {
  const noticeRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    noticeRef.current?.scrollIntoView?.({ block: "nearest" });
  }, []);

  return (
    <div className="low-ram" role="alert" ref={noticeRef}>
      <span className="t-subheadline">
        RAM is low: {lowRam.free}% free. {lowRam.asleep > 0 && "Your finished runs are asleep already. "}
        {getAppText(lowRam)}
      </span>
      <button type="button" className="btn btn-gray btn-sm" onClick={onLater}>
        Not Now
      </button>
      <button type="button" className="btn btn-sm" onClick={onStartAnyway}>
        Start Anyway
      </button>
    </div>
  );
}
