import { Icon } from "./icons";
import { Reminder, sendRequest } from "./api";
import { useState } from "react";

interface RemindersProps {
  reminders: Reminder[] | null;
  onChanged: () => void;
}

export default function Reminders({ reminders, onChanged }: RemindersProps) {
  const [failure, setFailure] = useState<string | null>(null);

  async function clearReminder(reminderId: number) {
    const error = await sendRequest(`/api/reminders/${reminderId}/clear`, "POST");
    setFailure(error);
    if (error === null) onChanged();
  }

  if (reminders === null) {
    return <p className="err">Could not load the reminders</p>;
  }

  if (reminders.length === 0) {
    return (
      <div className="card empty-state">
        <p className="empty-title">No reminders</p>
        <p>Reminders that the First mate or a session files show up here.</p>
      </div>
    );
  }

  return (
    <>
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      <ul className="card card-flush rows reminders">
        {reminders.map((reminder) => (
          <li key={reminder.id} className="reminder-row" data-testid={`reminder-${reminder.id}`}>
            <div className="reminder-main">
              <span className="cell-title">{reminder.text}</span>
              <span className="t-footnote subtle">
                {reminder.due ? `due ${reminder.due}` : "no due date"}
                {reminder.session_title && ` · from ${reminder.session_title}`}
              </span>
            </div>
            <button type="button" className="btn btn-gray btn-sm" onClick={() => clearReminder(reminder.id)}>
              <Icon name="check" />
              Clear
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}
