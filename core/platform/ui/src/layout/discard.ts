import { useCallback, useEffect, useRef, type FormEvent, type MouseEvent } from 'react';
import { useConfirmOrNative } from '../feedback/confirm.tsx';
import { t } from '../i18n/texts.ts';

/** Marks the panel that a saved form tells, so that it no longer counts as unsaved. */
const GUARD = 'data-discard-guard';
const SAVED = 'form:saved';

/** Call while the submit event is handled; call the result once it is saved, even if the form is gone by then. */
export function savedNotice(from: EventTarget | null | undefined): () => void {
  const host = from instanceof Element ? from.closest(`[${GUARD}]`) : null;
  return () => { host?.dispatchEvent(new Event(SAVED)); };
}

/**
 * Keeps what a person typed: closing a panel with unsaved input asks first, and so does leaving the page. Spread
 * `watch` on what holds the inputs; `changed` adds what the form itself knows (values set without typing).
 */
export function useDiscardGuard(onClose: () => void, changed = false) {
  const touched = useRef(false);
  const asking = useRef(false);
  const state = useRef({ onClose, changed });
  state.current = { onClose, changed };
  const confirm = useConfirmOrNative();
  const dirty = () => touched.current || state.current.changed;

  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => { if (dirty()) event.preventDefault(); };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, []);

  const close = useCallback(async () => {
    if (asking.current) return;
    if (!dirty()) return state.current.onClose();
    asking.current = true;
    const discard = await confirm({
      title: t('Close without saving?'),
      message: t('What you filled in will be lost. Are you sure you want to close?'),
      confirmLabel: t('Yes, close'),
      cancelLabel: t('No, keep editing'),
      destructive: true,
    });
    asking.current = false;
    if (discard) state.current.onClose();
  }, [confirm]);

  const touch = () => { touched.current = true; };
  const saved = useCallback(() => { touched.current = false; }, []);
  /** The ref of the panel: a form in it that saved says so here. */
  const host = useCallback((node: Element | null) => {
    node?.setAttribute(GUARD, '');
    node?.addEventListener(SAVED, saved);
  }, [saved]);
  const watch = {
    // Only what is inside: a panel opened above this one bubbles here too (React follows the tree, not the page).
    onChange: (event: FormEvent) => { if (event.currentTarget.contains(event.target as Node)) touch(); },
    // A choice from a list: lists and menus are pop-ups outside.
    onClick: (event: MouseEvent) => { if ((event.target as Element).closest('[role="option"], [role="menu"] [role^="menuitem"]')) touch(); },
  };
  return { close, watch, touch, saved, host };
}
