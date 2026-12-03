import { useState } from "react";
import { Modal } from "./Modal";

/** `onSubmit(null)` means skip: this and other encrypted files are left out. */
export function PasswordDialog({ name, wrong, onSubmit }: { name: string; wrong: boolean; onSubmit: (password: string | null) => void }) {
  const [password, setPassword] = useState("");
  return (
    <Modal title="Password required" onEscape={() => onSubmit(null)}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          onSubmit(password);
        }}
      >
        <p className="file-name" title={name}>{name}</p>
        {wrong && <p className="error" role="alert">That password didn't work. Please try again.</p>}
        <label>
          Password
          <input type="password" data-autofocus value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
        </label>
        <div className="actions">
          <button type="submit" className="primary" disabled={!password}>Unlock</button>
          <button type="button" onClick={() => onSubmit(null)}>Skip encrypted files</button>
        </div>
      </form>
    </Modal>
  );
}
