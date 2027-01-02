/** The studio's keys. They keep out of the way of whatever is being typed in, pressed or picked, and of open dialogs. */
import { useEffect, useRef } from 'react';

export type Shortcuts = Record<'play' | 'split' | 'save' | 'undo' | 'redo' | 'remove', () => void>;

/** Where a plain key already means something. */
const OWN_KEYS = 'input, textarea, select, button, a, [contenteditable="true"], [role="combobox"], [role="tab"], [role="dialog"], [role="listbox"], [role="menu"]';

const meant = (e: KeyboardEvent): keyof Shortcuts | null => {
  const key = e.key.toLowerCase();
  if (e.ctrlKey || e.metaKey) {
    if (key === 's') return 'save';
    if (key === 'z') return e.shiftKey ? 'redo' : 'undo';
    return key === 'y' ? 'redo' : null;
  }
  if (e.altKey) return null;
  if (key === ' ') return 'play';
  if (key === 's') return 'split';
  return key === 'delete' || key === 'backspace' ? 'remove' : null;
};

/** Listens while the studio is open. The studio puts what each key does now into the ref it gets back. */
export function useShortcuts() {
  const does = useRef<Shortcuts | null>(null);
  useEffect(() => {
    const pressed = (e: KeyboardEvent) => {
      const what = meant(e);
      const at = e.target as Element;
      if (!what || !does.current || at.closest('[role="dialog"]')) return;
      // Saving works from a field too; every other key belongs to the field, button or list it was pressed in.
      if (what !== 'save' && at.closest(OWN_KEYS)) return;
      e.preventDefault();
      does.current[what]();
    };
    window.addEventListener('keydown', pressed);
    return () => window.removeEventListener('keydown', pressed);
  }, []);
  return does;
}
