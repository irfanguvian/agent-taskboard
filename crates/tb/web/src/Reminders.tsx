import { useState } from "react";
import { Icon } from "./icons";
import { Reminder, sendRequest } from "./api";
import { isDue } from "./moments";

interface RemindersProps {
  reminders: Reminder[] | null;
  onChanged: () => void;
}

export default function Reminders({ reminders, onChanged }: RemindersProps) {
  const [failure, setFailure] = useState<string | null>(null);
  const dueReminders = reminders?.filter((reminder) => isDue(reminder.due)) ?? [];

  async function clearReminder(reminderId: number) {
    const error = await sendRequest(`/api/reminders/${reminderId}/clear`, "POST");
    setFailure(error);
    if (error === null) onChanged();
  }

  if (reminders !== null && dueReminders.length === 0) return null;

  return (
    <section className="home-part is-reminders" aria-label="Reminders">
      <div className="part-head">
        <h2 className="t-headline">Reminders</h2>
        {reminders !== null && <span className="t-footnote subtle num">{dueReminders.length}</span>}
      </div>
      {reminders === null && <p className="err">Couldn’t load the reminders.</p>}
      {failure !== null && (
        <p className="err" role="alert">
          {failure}
        </p>
      )}
      {dueReminders.length > 0 && (
        <ul className="card card-flush rows">
          {dueReminders.map((reminder) => (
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
      )}
    </section>
  );
}
