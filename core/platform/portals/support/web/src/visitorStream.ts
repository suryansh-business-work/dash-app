/**
 * The live stream of a visitor's own chat. The key goes in the body, so `fetch` reads it (an EventSource can only put
 * things in the address). It says only "something changed"; the page then asks how the chat stands. While there is no
 * stream (an older browser, a proxy that holds it back, a lost line) the page asks every few seconds as before.
 */
import { useEffect, useRef, type RefObject } from 'react';

/** The waits before listening again, the last one for every later try. */
const AGAIN_MS = [5_000, 15_000, 60_000];

/** Calls `onChange` when the chat changed. The ref says whether the stream is open now. */
export function useVisitorStream(url: string, chatKey: string, onChange: () => void): RefObject<boolean> {
  const open = useRef(false);
  const latest = useRef(onChange);
  latest.current = onChange;
  useEffect(() => {
    const stop = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    let tries = 0;
    const read = async (body: ReadableStream<Uint8Array>) => {
      const lines = body.getReader();
      const words = new TextDecoder();
      let rest = '';
      for (;;) {
        const { done, value } = await lines.read();
        if (done) return;
        const events = (rest + words.decode(value, { stream: true })).split('\n\n');
        rest = events.pop()!;
        open.current = true;
        tries = 0;
        if (events.some((e) => e.startsWith('event: changed'))) latest.current();
      }
    };
    const listen = async () => {
      try {
        const res = await fetch(url, {
          method: 'POST', headers: { 'content-type': 'application/json', 'x-portal-request': '1' }, credentials: 'same-origin', body: JSON.stringify({ key: chatKey }), signal: stop.signal,
        });
        // The chat is gone, or this server has no stream: asking tells.
        if (res.status === 404) return;
        if (res.ok) await read(res.body!);
      } catch { /* The page asks meanwhile. */ }
      open.current = false;
      if (!stop.signal.aborted) timer = setTimeout(() => void listen(), AGAIN_MS[Math.min(tries++, AGAIN_MS.length - 1)]);
    };
    void listen();
    return () => {
      stop.abort();
      clearTimeout(timer);
    };
  }, [url, chatKey]);
  return open;
}
