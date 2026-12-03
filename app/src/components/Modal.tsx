import { useEffect, useRef, type ReactNode } from "react";

/** A native modal <dialog>: traps focus, and Esc calls `onEscape`. Focuses the element marked `data-autofocus`. */
export function Modal({ title, onEscape, children }: { title: string; onEscape: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current!;
    d.showModal();
    // showModal() focuses the first focusable element; React's autoFocus doesn't survive it.
    d.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => d.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-labelledby="modal-title"
      onCancel={(e) => {
        e.preventDefault();
        onEscape();
      }}
    >
      <h2 id="modal-title">{title}</h2>
      {children}
    </dialog>
  );
}
