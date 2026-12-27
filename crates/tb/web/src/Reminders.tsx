import AgentRow, { AgentGroup, useRowRequest } from "./AgentRow";
import { Reminder, sendRequest } from "./api";
import { isDue } from "./moments";

interface ReminderRowProps {
  reminder: Reminder;
  onChanged: () => void;
}

function ReminderRow({ reminder, onChanged }: ReminderRowProps) {
  const { isBusy, failure, runRequest } = useRowRequest({ onChanged });
  const due = reminder.due ? `due ${reminder.due}` : "no due date";
  return (
    <AgentRow
      testId={`reminder-${reminder.id}`}
      look="queued"
      title={reminder.text}
      text={reminder.session_title ? `${due} · from ${reminder.session_title}` : due}
      actions={
        <button type="button" className="btn" disabled={isBusy} onClick={() => runRequest(() => sendRequest(`/api/reminders/${reminder.id}/clear`, "POST"))}>
          Clear
        </button>
      }
      failure={failure}
    />
  );
}

interface RemindersProps {
  reminders: Reminder[] | null;
  onChanged: () => void;
}

export default function Reminders({ reminders, onChanged }: RemindersProps) {
  if (reminders === null) return <AgentGroup name="Reminders" empty={<p className="agent-quiet err">Couldn’t load the reminders.</p>} />;
  const dueReminders = reminders.filter((reminder) => isDue(reminder.due));
  return (
    <AgentGroup name="Reminders" count={dueReminders.length}>
      {dueReminders.map((reminder) => (
        <ReminderRow key={reminder.id} reminder={reminder} onChanged={onChanged} />
      ))}
    </AgentGroup>
  );
}
