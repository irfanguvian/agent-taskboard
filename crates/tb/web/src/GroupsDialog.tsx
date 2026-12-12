import { FormEvent, RefObject, useEffect, useRef, useState } from "react";
import Sheet from "./Sheet";
import { Group, sendRequest } from "./api";

function countTickets(count: number, kind: string): string {
  return `${count} ${kind} ${count === 1 ? "ticket" : "tickets"}`;
}

function getDeleteBlock(group: Group): string | null {
  const open = group.open_tickets ?? 0;
  const finished = group.finished_tickets ?? 0;
  if (open > 0) return `It has ${countTickets(open, "open")}. Finish ${open === 1 ? "it" : "them"} first.`;
  if (finished > 0 && group.name.toLowerCase() === "no group") return `Delete its ${countTickets(finished, "finished")} in History first.`;
  return null;
}

function keepFocusInside(listRef: RefObject<HTMLUListElement | null>) {
  if (document.activeElement === document.body) listRef.current?.closest<HTMLElement>('[role="dialog"]')?.focus();
}

interface GroupsDialogProps {
  groups: Group[];
  onChanged: () => void;
  onGone: (groupId: number) => void;
  onClose: () => void;
}

interface GroupEditorProps {
  group: Group;
  otherGroups: Group[];
  listRef: RefObject<HTMLUListElement | null>;
  onChanged: () => void;
  onGone: (groupId: number) => void;
}

function GroupEditor({ group, otherGroups, listRef, onChanged, onGone }: GroupEditorProps) {
  const [name, setName] = useState(group.name);
  const [mergeFromId, setMergeFromId] = useState("");
  const [isAskingDelete, setIsAskingDelete] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const deleteBlock = getDeleteBlock(group);
  const finishedTickets = group.finished_tickets ?? 0;

  useEffect(() => keepFocusInside(listRef), [isAskingDelete, listRef]);

  async function renameGroup(event: FormEvent) {
    event.preventDefault();
    if (name.trim() === "") return;
    const error = await sendRequest(`/api/groups/${group.id}`, "PATCH", { name: name.trim() });
    setFailure(error);
    if (error === null) onChanged();
  }

  async function mergeGroup(event: FormEvent) {
    event.preventDefault();
    if (mergeFromId === "") return;
    const error = await sendRequest(`/api/groups/${group.id}/merge`, "POST", { from: Number(mergeFromId) });
    setFailure(error);
    if (error === null) onGone(Number(mergeFromId));
  }

  async function putGroupFirst() {
    const error = await sendRequest(`/api/groups/${group.id}/priority`, "POST", { to: "top" });
    setFailure(error);
    if (error === null) onChanged();
  }

  async function deleteGroup() {
    const error = await sendRequest(`/api/groups/${group.id}`, "DELETE");
    setFailure(error);
    setIsAskingDelete(false);
    if (error === null) onGone(group.id);
  }

  return (
    <li className="group-editor">
      <form className="field" onSubmit={renameGroup}>
        <label htmlFor={`rename-${group.id}`}>Rename {group.name}</label>
        <div className="inline-form">
          <input id={`rename-${group.id}`} value={name} onChange={(event) => setName(event.target.value)} />
          <button type="submit" className="btn btn-gray btn-sm" aria-label={`Save ${group.name}`} disabled={name.trim() === ""}>
            Save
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
      <button type="button" className="btn btn-gray btn-sm" onClick={putGroupFirst}>
        Put {group.name} first in the queue
      </button>
      {isAskingDelete ? (
        <div className="group-delete">
          <p className="t-footnote">
            Delete {group.name}?
            {finishedTickets > 0 && ` Its ${countTickets(finishedTickets, "finished")} ${finishedTickets === 1 ? "stays" : "stay"} in History, under No group.`}
          </p>
          <div className="inline-form">
            <button type="button" className="btn btn-danger-fill btn-sm" onClick={deleteGroup}>
              Delete Group
            </button>
            <button type="button" className="btn btn-gray btn-sm" onClick={() => setIsAskingDelete(false)}>
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <div className="group-delete">
          <button
            type="button"
            className="btn btn-danger btn-sm"
            aria-label={`Delete ${group.name}`}
            disabled={deleteBlock !== null}
            onClick={() => setIsAskingDelete(true)}
          >
            Delete
          </button>
          {deleteBlock !== null && <p className="t-footnote subtle">{deleteBlock}</p>}
        </div>
      )}
      {failure !== null && <p className="err">{failure}</p>}
    </li>
  );
}

export default function GroupsDialog({ groups, onChanged, onGone, onClose }: GroupsDialogProps) {
  const listRef = useRef<HTMLUListElement>(null);

  useEffect(() => keepFocusInside(listRef), [groups.length]);

  return (
    <Sheet labelledBy="groups-title" onClose={onClose}>
      <h2 className="sheet-title" id="groups-title">
        Groups
      </h2>
      {groups.length === 0 ? (
        <p className="subtle">No groups yet.</p>
      ) : (
        <ul className="group-editors" ref={listRef}>
          {groups.map((group) => (
            <GroupEditor
              key={group.id}
              group={group}
              otherGroups={groups.filter((other) => other.id !== group.id)}
              listRef={listRef}
              onChanged={onChanged}
              onGone={onGone}
            />
          ))}
        </ul>
      )}
      <div className="sheet-actions">
        <button type="button" className="btn btn-gray" onClick={onClose}>
          Close
        </button>
      </div>
    </Sheet>
  );
}
