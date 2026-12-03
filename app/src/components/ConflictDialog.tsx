import { useState } from "react";
import type { ConflictAction } from "../api";
import { Modal } from "./Modal";

export function ConflictDialog({ name, onAnswer, onCancel }: { name: string; onAnswer: (action: ConflictAction, applyToAll: boolean) => void; onCancel: () => void }) {
  const [applyToAll, setApplyToAll] = useState(false);
  const choose = (action: ConflictAction) => onAnswer(action, applyToAll);
  return (
    <Modal title="File already exists" onEscape={() => choose("skip")}>
      <p className="file-name" title={name}>{name}</p>
      <p className="muted">A file with this name is already in the destination folder.</p>
      <label className="check">
        <input type="checkbox" checked={applyToAll} onChange={(e) => setApplyToAll(e.target.checked)} />
        Do this for all remaining conflicts
      </label>
      <div className="actions">
        <button className="primary" data-autofocus onClick={() => choose("rename")}>Keep both</button>
        <button onClick={() => choose("overwrite")}>Replace</button>
        <button onClick={() => choose("skip")}>Skip</button>
        <button className="link" onClick={onCancel}>Cancel extraction</button>
      </div>
    </Modal>
  );
}
