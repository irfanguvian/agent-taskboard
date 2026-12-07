import { FormEvent, useState } from "react";
import { Group, sendRequest } from "./api";
import { Icon } from "./icons";

interface GroupRailProps {
  groups: Group[];
  selectedGroupId: number | null;
  onSelect: (groupId: number | null) => void;
  onChanged: () => void;
}

interface GroupEditorProps {
  group: Group;
  otherGroups: Group[];
  onRenamed: () => void;
  onMerged: (mergedGroupId: number) => void;
}

function GroupEditor({ group, otherGroups, onRenamed, onMerged }: GroupEditorProps) {
  const [name, setName] = useState(group.name);
  const [mergeFromId, setMergeFromId] = useState("");
  const [failure, setFailure] = useState<string | null>(null);

  async function renameGroup(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") return;
    const error = await sendRequest(`/api/groups/${group.id}`, "PATCH", { name: name.trim() });
    setFailure(error);
    if (error === null) onRenamed();
  }

  async function mergeGroup(event: FormEvent) {
    event.preventDefault();
    if (mergeFromId === "") return;
    const error = await sendRequest(`/api/groups/${group.id}/merge`, "POST", { from: Number(mergeFromId) });
    setFailure(error);
    if (error === null) onMerged(Number(mergeFromId));
  }

  return (
    <div className="group-editor">
      <form className="field" onSubmit={renameGroup}>
        <label htmlFor={`rename-${group.id}`}>Group name</label>
        <div className="inline-form">
          <input id={`rename-${group.id}`} value={name} onChange={(event) => setName(event.target.value)} />
          <button type="submit" className="btn btn-gray btn-sm" disabled={name.trim() === ""}>
            Rename
          </button>
        </div>
      </form>
      {otherGroups.length > 0 && (
        <form className="field" onSubmit={mergeGroup}>
          <label htmlFor={`merge-${group.id}`}>Merge another group into {group.name}</label>
          <div className="inline-form">
            <select id={`merge-${group.id}`} value={mergeFromId} onChange={(event) => setMergeFromId(event.target.value)}>
              <option value="">Choose a group</option>
              {otherGroups.map((other) => (
                <option key={other.id} value={other.id}>
                  {other.name}
                </option>
              ))}
            </select>
            <button type="submit" className="btn btn-gray btn-sm" disabled={mergeFromId === ""}>
              Merge
            </button>
          </div>
        </form>
      )}
      {failure !== null && <p className="err">{failure}</p>}
    </div>
  );
}

export default function GroupRail({ groups, selectedGroupId, onSelect, onChanged }: GroupRailProps) {
  const [editingGroupId, setEditingGroupId] = useState<number | null>(null);
  const totalWaiting = groups.reduce((total, group) => total + group.waiting, 0);

  function handleRenamed() {
    setEditingGroupId(null);
    onChanged();
  }

  function handleMerged(mergedGroupId: number) {
    setEditingGroupId(null);
    if (selectedGroupId === mergedGroupId) onSelect(null);
    onChanged();
  }

  return (
    <aside className="side" aria-label="Groups">
      <p className="brand">Taskboard</p>
      <p className="nav-h">Groups</p>
      <ul className="group-list">
        <li>
          <button
            type="button"
            className="group-button"
            data-testid="group-all"
            data-waiting={String(totalWaiting > 0)}
            aria-pressed={selectedGroupId === null}
            onClick={() => onSelect(null)}
          >
            <span className="group-name">All</span>
          </button>
        </li>
        {groups.map((group) => (
          <li key={group.id}>
            <div className="group-line">
              <button
                type="button"
                className="group-button"
                data-testid={`group-${group.id}`}
                data-waiting={String(group.waiting > 0)}
                aria-pressed={selectedGroupId === group.id}
                onClick={() => onSelect(group.id)}
              >
                <span className="group-name">{group.name}</span>
                <span className="group-counts t-footnote">
                  <span>{group.running} running</span>
                  {group.waiting > 0 && <span className="pill hue-peach">{group.waiting} waiting</span>}
                </span>
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label={`Edit group ${group.name}`}
                aria-expanded={editingGroupId === group.id}
                onClick={() => setEditingGroupId(editingGroupId === group.id ? null : group.id)}
              >
                <Icon name={editingGroupId === group.id ? "x" : "pencil"} />
              </button>
            </div>
            {editingGroupId === group.id && (
              <GroupEditor
                group={group}
                otherGroups={groups.filter((other) => other.id !== group.id)}
                onRenamed={handleRenamed}
                onMerged={handleMerged}
              />
            )}
          </li>
        ))}
      </ul>
    </aside>
  );
}
