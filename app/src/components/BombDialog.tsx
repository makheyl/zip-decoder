import { Modal } from "./Modal";

export function BombDialog({ warning, onProceed, onCancel }: { warning: string; onProceed: () => void; onCancel: () => void }) {
  return (
    <Modal title="This archive may be a zip bomb" onEscape={onCancel}>
      <p>{warning}</p>
      <p className="muted">Only continue if you trust where it came from and have enough free disk space.</p>
      <div className="actions">
        <button className="primary" data-autofocus onClick={onCancel}>Don't extract</button>
        <button className="danger" onClick={onProceed}>Extract anyway</button>
      </div>
    </Modal>
  );
}
