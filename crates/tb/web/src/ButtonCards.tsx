import { Fragment, useState } from "react";
import LowRamNotice from "./LowRamNotice";
import { Answer, LowRam, Session, TaskButton, askServer } from "./api";
import { Icon } from "./icons";
import { formatDayAndHour, formatNextRun } from "./moments";
import { formatClockTime, getDaysText } from "./repeat";
import { isRunRunning } from "./runs";

export interface PressAnswer {
  session: Session;
  already_running: boolean;
}

function getRepeatText({ every_hours, until, days }: TaskButton): string | null {
  if (every_hours === undefined || until === undefined || days === undefined) return null;
  if (every_hours === 0) return `Once a day, ${getDaysText(days)}`;
  return `Every ${every_hours === 1 ? "hour" : `${every_hours} hours`} until ${formatClockTime(until)}`;
}

function getButtonLines(button: TaskButton, isRunning: boolean, auditPlaces: number): string[] {
  if (button.kind === "audit" && button.last_run_at !== null && auditPlaces > 0) {
    return [`${formatDayAndHour(button.last_run_at)}, ${auditPlaces} ${auditPlaces === 1 ? "place" : "places"}`];
  }
  if (button.repeats && button.next_run_at !== null) {
    const next = `${isRunning ? "Running now, next" : "Next"} ${formatNextRun(button.next_run_at)}`;
    return [next, getRepeatText(button)].filter((line) => line !== null);
  }
  if (isRunning) return ["Running now"];
  return [button.last_run_at === null ? "Not used yet" : `Last: ${formatDayAndHour(button.last_run_at)}`];
}

interface ButtonCardProps {
  button: TaskButton;
  isRunning: boolean;
  isBusy: boolean;
  auditPlaces: number;
  onPress: () => void;
  onEdit: () => void;
}

function ButtonCard({ button, isRunning, isBusy, auditPlaces, onPress, onEdit }: ButtonCardProps) {
  return (
    <div className="command-button" data-testid={`button-${button.id}`}>
      <button type="button" className="command-press cut" title={button.prompt || undefined} disabled={isBusy} onClick={onPress}>
        {button.name}
        {getButtonLines(button, isRunning, auditPlaces).map((line) => (
          <Fragment key={line}>
            {" "}
            <small>{line}</small>
          </Fragment>
        ))}
      </button>
      <button type="button" className="command-edit" aria-label={`Edit ${button.name}`} title={`Edit ${button.name}`} onClick={onEdit}>
        <Icon name="more" />
      </button>
    </div>
  );
}

interface ButtonCardsProps {
  buttons: TaskButton[] | null;
  isFailed: boolean;
  sessions: Session[];
  auditPlaces: number;
  onPressed: (button: TaskButton, answer: PressAnswer) => void;
  onOpenAudit: () => void;
  onEdit: (button: TaskButton) => void;
  onNew: () => void;
}

export default function ButtonCards({
  buttons,
  isFailed,
  sessions,
  auditPlaces,
  onPressed,
  onOpenAudit,
  onEdit,
  onNew,
}: ButtonCardsProps) {
  const [pressedId, setPressedId] = useState<number | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [lowRamStop, setLowRamStop] = useState<{ button: TaskButton; lowRam: LowRam } | null>(null);

  async function pressButton(button: TaskButton, force = false) {
    if (button.kind === "audit") {
      onOpenAudit();
      return;
    }
    setPressedId(button.id);
    setFailure(null);
    setLowRamStop(null);
    const { body, error, lowRam }: Answer<PressAnswer> = await askServer(`/api/buttons/${button.id}/press`, "POST", { force });
    setPressedId(null);
    if (body !== null) onPressed(button, body);
    else if (lowRam !== null) setLowRamStop({ button, lowRam });
    else setFailure(error);
  }

  return (
    <section aria-label="Buttons">
      {lowRamStop !== null && (
        <LowRamNotice
          lowRam={lowRamStop.lowRam}
          onLater={() => setLowRamStop(null)}
          onStartAnyway={() => pressButton(lowRamStop.button, true)}
        />
      )}
      {failure !== null && (
        <p className="err command-state" role="alert">
          {failure}
        </p>
      )}
      <div className="command-saved">
        {isFailed && <p className="err">Couldn’t load the buttons.</p>}
        {buttons === null && !isFailed && <div className="skel command-saved-wait" />}
        {buttons?.length === 0 && <p className="subtle">No buttons yet. Make one for a prompt you use often.</p>}
        {buttons?.map((button) => (
          <ButtonCard
            key={button.id}
            button={button}
            isRunning={sessions.some((session) => isRunRunning(session) && session.button_id === button.id)}
            isBusy={pressedId === button.id}
            auditPlaces={auditPlaces}
            onPress={() => pressButton(button)}
            onEdit={() => onEdit(button)}
          />
        ))}
        <button type="button" className="btn btn-quiet" onClick={onNew}>
          <Icon name="plus" />
          New Button
        </button>
      </div>
    </section>
  );
}
