import Box, { type BoxProps } from '@mui/material/Box';
import { useForkRef } from '@mui/material/utils';
import { useEffect, useRef, useState, type ComponentPropsWithRef, type RefObject } from 'react';

const REACHABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex="0"]';

/** Whether only a pointer could scroll the box now: it holds nothing to tab to and is larger inside than outside. */
export function needsKeyboard(box: HTMLElement): boolean {
  // What is in a disabled group (a record that is only read) may keep its tab index: it is no way in.
  if ([...box.querySelectorAll(REACHABLE)].some((el) => !el.closest(':disabled'))) return false;
  return box.scrollWidth > box.clientWidth + 1 || box.scrollHeight > box.clientHeight + 1;
}

/** Follows the box and its content: whether the box itself must be a tab stop, so the arrow keys can scroll it. */
export function useScrollStop(ref: RefObject<HTMLElement | null>): boolean {
  const [stop, setStop] = useState(false);
  useEffect(() => {
    const node = ref.current!;
    const measure = () => setStop(needsKeyboard(node));
    const sizes = new ResizeObserver(measure);
    const follow = () => {
      sizes.disconnect();
      for (const item of [node, ...node.children]) sizes.observe(item);
      measure();
    };
    follow();
    const content = new MutationObserver(follow);
    content.observe(node, { childList: true, subtree: true });
    return () => {
      sizes.disconnect();
      content.disconnect();
    };
  }, [ref]);
  return stop;
}

/** The scrolling part of every dialog (the theme puts it into MUI's `DialogContent`): a tab stop while only a pointer could scroll it. */
export function DialogArea({ ref, ...div }: Readonly<ComponentPropsWithRef<'div'>>) {
  const own = useRef<HTMLDivElement>(null);
  const both = useForkRef(own, ref);
  const stop = useScrollStop(own);
  const [title, setTitle] = useState<string | null>();
  useEffect(() => setTitle(own.current!.closest('[role="dialog"]')?.getAttribute('aria-labelledby')), []);
  return <div ref={both} {...div} {...(stop && { role: 'group', tabIndex: 0, 'aria-labelledby': title ?? undefined })} />;
}

/**
 * A box that scrolls its content (a wide table, a long list) sideways by default. While there is something to scroll
 * and nothing inside to tab to, the box itself is a tab stop with a name, so the arrow keys scroll it.
 */
export function ScrollBox({ label, children, sx, ...box }: Readonly<{ label: string } & Omit<BoxProps, 'ref' | 'role' | 'tabIndex'>>) {
  const ref = useRef<HTMLDivElement>(null);
  const stop = useScrollStop(ref);
  return (
    <Box ref={ref} {...box} {...(stop && { role: 'group', tabIndex: 0, 'aria-label': label })} sx={[{ overflowX: 'auto' }, ...(Array.isArray(sx) ? sx : [sx])]}>
      {children}
    </Box>
  );
}
