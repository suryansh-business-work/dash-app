/**
 * The visitor's side of live chat, on the help page. The chat button on an organization's own site (public/chat.js)
 * opens this page in a small window.
 *
 * Starting a chat answers a key, which only this browser keeps and sends with every call, so closing the window loses
 * nothing. While AI has the chat the page asks for its answer after each message.
 *
 * A live stream says when the chat changed, and the page looks at once. Without the stream it looks every few seconds.
 */
import { ApiError, errorMessage, Form, FormScope, FormSubmit, FormText, formatDateTime, Loading, request, usePolling, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useRef, useState } from 'react';
import { ByDay, wasRead } from './common.tsx';
import { FormFiles, keysOf, type VisitorFile } from './files.tsx';
import { Bubble, RateBox, Trap, type Said } from './publicKit.tsx';
import { startChatSchema, visitorReplySchema } from './schemas.ts';
import { useVisitorStream } from './visitorStream.ts';

type VisitorView = {
  status: 'waiting' | 'active' | 'closed';
  agent: string | null;
  withAi: boolean;
  typing: boolean;
  readAt: string | null;
  rating: number | null;
  mayReply: boolean;
  welcome: string;
  /** What to read outside the opening hours; nothing while people are there. */
  away?: string | null;
  /** When the chat closes by itself, if nobody writes. */
  closesAt?: string | null;
  messages: Said[];
};

/** Files of one message; the server also limits a whole chat. */
const MOST_FILES = 5;
const POLL_MS = 4_000;
/** How long the page may go without looking while the stream is open: the team sees the visitor as there for 20 seconds. */
const REST_MS = 15_000;
/** "Typing" is said while a key was pressed this lately. */
const TYPING_MS = 5_000;

/** The key of this browser's chat with an organization. A browser that keeps nothing loses the chat on a reload. */
const slot = (org: string) => `dashapp.chat.${org}`;
function kept(org: string): string | null {
  try {
    return localStorage.getItem(slot(org));
  } catch {
    return null;
  }
}
function keep(org: string, key: string | null) {
  try {
    if (key) localStorage.setItem(slot(org), key);
    else localStorage.removeItem(slot(org));
  } catch { /* This page's memory does. */ }
}

export function VisitorChat({ org, base, welcome, away, from, maxMb }: Readonly<{ org: string; base: string; welcome: string; away?: string | null; from: string; maxMb: number }>) {
  const [key, setKey] = useState(() => kept(org));
  const remember = (next: string | null) => {
    keep(org, next);
    setKey(next);
  };
  return key
    ? <Conversation key={key} base={base} chatKey={key} maxMb={maxMb} onGone={() => remember(null)} />
    : <StartChat base={base} welcome={welcome} away={away} from={from} onStarted={remember} />;
}

function StartChat({ base, welcome, away, from, onStarted }: Readonly<{ base: string; welcome: string; away?: string | null; from: string; onStarted: (key: string) => void }>) {
  const [thanks, setThanks] = useState<string | null>(null);
  const form = useSchemaForm(startChatSchema, {
    defaultValues: { visitor: '', email: '', message: '', website: '' },
    onSubmit: async (values) => {
      const made = await request<{ key?: string; message?: string }>(`${base}/chats`, { method: 'POST', body: { ...values, ...(from ? { pageUrl: from } : {}) } });
      if (made.key) onStarted(made.key);
      else setThanks(made.message!);
    },
  });
  if (thanks) return <Alert severity="success">{thanks}</Alert>;
  return (
    <Form form={form} spacing={1.5}>
      <Typography variant="body1">{welcome}</Typography>
      {away && <Alert severity="info">{away}</Alert>}
      <FormText name="message" label="Your message" size="small" multiline minRows={3} />
      <FormText name="visitor" label="Your name (optional)" size="small" />
      <FormText name="email" label="Email (optional), so we can answer later too" size="small" />
      <Trap />
      <Box><FormSubmit busyLabel="Starting…">Start the chat</FormSubmit></Box>
    </Form>
  );
}

/** Who answers now, in a line. */
function state(v: VisitorView): string {
  if (v.status === 'closed') return 'This chat is closed.';
  if (v.typing) return `${v.agent ?? 'Our team'} is typing…`;
  if (v.withAi) return v.away ? 'An AI assistant answers while our team is away.' : 'An AI assistant answers first. You can ask for a person at any time.';
  if (v.away && !v.agent) return 'Our team will answer you here when it is back.';
  return v.agent ? `You are chatting with ${v.agent}.` : 'A person from our team will answer you here.';
}

function Conversation({ base, chatKey, maxMb, onGone }: Readonly<{ base: string; chatKey: string; maxMb: number; onGone: () => void }>) {
  const [view, setView] = useState<VisitorView | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // The chat could not be read. The next look that works clears it, and leaves what an action was refused for.
  const [lost, setLost] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [thinking, setThinking] = useState(false);
  const asking = useRef(false);
  const pressed = useRef(0);
  const looking = useRef(false);
  const looked = useRef(0);
  /** The chat changed and the page did not look yet. */
  const due = useRef(false);
  const end = useRef<HTMLDivElement>(null);

  const call = (step: string, more: Record<string, unknown> = {}) =>
    request<VisitorView>(`${base}/chats/${step}`, { method: 'POST', body: { key: chatKey, ...more } });
  const openFile = (file: string) =>
    fetch(`${base}/chats/file`, { method: 'POST', headers: { 'content-type': 'application/json', 'x-portal-request': '1' }, credentials: 'same-origin', body: JSON.stringify({ key: chatKey, file }) });
  const failed = (error: unknown, say: (text: string) => void) => {
    if (error instanceof ApiError && error.status === 404) onGone();
    else say(errorMessage(error));
  };

  /** The assistant's turn, while AI has the chat and the visitor wrote last. */
  const turn = async (now: VisitorView) => {
    if (asking.current || !now.withAi || now.status === 'closed' || now.messages.findLast((m) => m.who !== 'notice')?.who !== 'you') return;
    asking.current = true;
    setThinking(true);
    try {
      setView(await call('assistant'));
    } catch (error) {
      failed(error, setLost);
    } finally {
      asking.current = false;
      setThinking(false);
    }
  };

  const look = async () => {
    looking.current = true;
    due.current = false;
    looked.current = Date.now();
    try {
      const now = await call('look', { typing: Date.now() - pressed.current < TYPING_MS });
      setView(now);
      setLost(null);
      await turn(now);
    } catch (error) {
      failed(error, setLost);
    } finally {
      looking.current = false;
    }
  };
  // A page that nobody sees reads nothing: it looks when it is shown again.
  const streaming = useVisitorStream(`${base}/chats/live`, chatKey, () => {
    due.current = true;
    if (!busy && !looking.current && document.visibilityState === 'visible') void look();
  });
  /** Nothing to ask for: the stream would say so, nobody types, and the team still sees the visitor. */
  const rests = () => {
    const now = Date.now();
    return streaming.current && !due.current && !lost && !view?.typing && now - pressed.current > TYPING_MS + POLL_MS && now - looked.current < REST_MS;
  };
  usePolling(() => (looking.current || rests() ? undefined : look()), { intervalMs: POLL_MS, immediate: !view, enabled: !busy });

  const count = view?.messages.length ?? 0;
  useEffect(() => end.current?.scrollIntoView?.({ block: 'nearest' }), [count]);

  const act = async (step: string, more?: Record<string, unknown>) => {
    setProblem(null);
    setBusy(true);
    try {
      const now = await call(step, more);
      setView(now);
      return now;
    } catch (error) {
      failed(error, setProblem);
      return null;
    } finally {
      setBusy(false);
    }
  };
  const form = useSchemaForm(visitorReplySchema, {
    defaultValues: { body: '', files: [] as VisitorFile[] },
    onSubmit: async ({ body, files }) => {
      pressed.current = 0;
      const now = await act('messages', { message: body, files: keysOf(files) });
      if (!now) return;
      form.reset();
      await turn(now);
    },
  });

  if (!view) return lost ? <Alert severity="error">{lost}</Alert> : <Loading />;
  const closed = view.status === 'closed';
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" color="text.secondary" role="status">{state(view)}</Typography>
      {view.away && !view.agent && !closed && <Alert severity="info">{view.away}</Alert>}
      <Stack spacing={1} role="log" aria-label="Messages" sx={{ maxHeight: 420, overflowY: 'auto', py: 1 }}>
        <Bubble said={{ id: 'welcome', who: 'notice', name: null, body: view.welcome, files: 0, at: '' }} />
        <ByDay items={view.messages} at={(m) => m.at}>{(m) => <Bubble said={m} read={m.who === 'you' && wasRead(m.at, view.readAt)} open={openFile} />}</ByDay>
        {thinking && <Typography variant="caption" color="text.secondary">The assistant is writing…</Typography>}
        <Box ref={end} />
      </Stack>
      {view.closesAt && <Typography variant="caption" color="text.secondary">This chat closes by itself on {formatDateTime(view.closesAt)} when nobody writes.</Typography>}
      {(problem ?? lost) && <Alert severity="error">{problem ?? lost}</Alert>}
      {closed && (view.rating !== null
        ? <Alert severity="success">You gave us {view.rating} of 5. Thank you!</Alert>
        : <RateBox busy={busy} onSend={(rating, comment) => act('rating', { rating, comment })} />)}
      {view.mayReply && (
        <FormScope value={form}>
          <FormText
            name="body"
            label="Message"
            onChange={() => { pressed.current = Date.now(); }}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.shiftKey) return;
              e.preventDefault();
              if (!busy && !thinking) void form.submit();
            }}
            size="small"
            multiline
            maxRows={6}
            slotProps={{ htmlInput: { maxLength: 2000 } }}
            hint={closed ? 'Writing opens this chat again.' : undefined}
          />
          <FormFiles base={base} purpose="chat" label="Add files" hint={`Pictures, PDF and office files, up to ${maxMb} MB each.`} most={MOST_FILES} maxMb={maxMb} disabled={busy} />
        </FormScope>
      )}
      <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
        {view.mayReply && <Button variant="contained" color="inherit" disabled={busy || thinking} onClick={() => void form.submit()}>Send</Button>}
        {view.withAi && !closed && <Button color="inherit" disabled={busy} onClick={() => void act('person')}>Talk to a person</Button>}
        {closed
          ? <Button color="inherit" onClick={onGone}>New chat</Button>
          : <Button color="inherit" disabled={busy} onClick={() => void act('close')}>Close the chat</Button>}
      </Stack>
    </Stack>
  );
}
