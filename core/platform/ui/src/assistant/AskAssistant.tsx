import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { ApiError, errorMessage } from '../api.ts';
import { usePolling } from '../feedback/usePolling.ts';
import { t } from '../i18n/texts.ts';
import { Card, KeyValues } from '../kit/display.tsx';
import { DetailDrawer } from '../layout/SideDrawer.tsx';
import type { Row } from '../search/searchApi.ts';
import type { Session, SessionApp, SessionOrg } from '../types.ts';
import {
  askAssistant, assistantApp, assistantPage, callAssistant, recordsFor, type AssistantAction, type AssistantChat, type AssistantMessage, type AssistantStart,
} from './assistantApi.ts';

const LONGEST = 2000;
const NOTHING: AssistantChat = { messages: [], actions: [] };
/** How many of the records that went along are shown as links. */
const SHOWN = 6;

/** Text of the assistant or the person, with its lines. */
function Said({ who, mine = false, children }: Readonly<{ who: string; mine?: boolean; children: ReactNode }>) {
  return (
    <Box sx={{ alignSelf: mine ? 'flex-end' : 'flex-start', maxWidth: '100%', minWidth: 0, p: 1.5, borderRadius: 2, border: 1, borderColor: 'divider', bgcolor: mine ? 'action.hover' : 'background.paper' }}>
      <Typography variant="caption" color="text.secondary" component="div">{who}</Typography>
      <Typography variant="body2" component="div" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{children}</Typography>
    </Box>
  );
}

/** A change the assistant prepared: it is made only after a yes. */
function Proposal({ action: a, busy, onDecide }: Readonly<{ action: AssistantAction; busy: boolean; onDecide: (yes: boolean) => void }>) {
  return (
    <Card title={a.label}>
      <Stack spacing={1.5}>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{a.summary}</Typography>
        <KeyValues items={a.details.map((d): [string, string] => [d.label, d.value])} />
        {a.result && <Typography variant="body2">{a.result}</Typography>}
        {a.status === 'pending' && (
          <Stack direction="row" sx={{ gap: 1 }}>
            <Button variant="contained" size="small" disabled={busy} onClick={() => onDecide(true)}>{t('Yes, do it')}</Button>
            <Button color="inherit" size="small" disabled={busy} onClick={() => onDecide(false)}>{t('No')}</Button>
          </Stack>
        )}
      </Stack>
    </Card>
  );
}

function Answer({ message: m, name, onStop }: Readonly<{ message: AssistantMessage; name: string; onStop: () => void }>) {
  if (m.status === 'thinking') {
    return (
      <Said who={name}>
        <Stack direction="row" component="span" sx={{ gap: 1.5, alignItems: 'center' }}>
          <CircularProgress size={16} aria-hidden />
          {t('Working on it…')}
          <Button size="small" color="inherit" onClick={onStop}>{t('Stop')}</Button>
        </Stack>
      </Said>
    );
  }
  return (
    <>
      <Said who={name}>{m.answer || t('No answer.')}</Said>
      {m.doubt && <Alert severity="warning">{m.doubt}</Alert>}
      {m.sources.length > 0 && <Typography variant="caption" color="text.secondary">{t('From: {{titles}}', { titles: m.sources.map((s) => s.title).join(', ') })}</Typography>}
    </>
  );
}

/** The records that were read for the last question, to open them. */
function Found({ rows }: Readonly<{ rows: readonly Row[] }>) {
  if (rows.length === 0) return null;
  return (
    <Box component="section" aria-label={t('Records found for this question')}>
      <Typography variant="caption" color="text.secondary" component="div">{t('Records found for this question')}</Typography>
      {rows.slice(0, SHOWN).map((r) => (
        <Typography key={r.key} variant="body2" noWrap><Link href={r.href}>{r.title}</Link>{` · ${r.where}`}</Typography>
      ))}
    </Box>
  );
}

type Trouble = { text: string; limit: boolean };
const troubleOf = (err: unknown): Trouble => ({ text: errorMessage(err), limit: err instanceof ApiError && !!(err.body as { limit?: unknown } | null)?.limit });

type PanelProps = Readonly<{ app: SessionApp; session: Session; org: SessionOrg; page: string; chat: string | null; onChat: (chat: string | null) => void; onName: (name: string) => void }>;

function Panel({ app, session, org, page, chat, onChat, onName }: PanelProps) {
  const [start, setStart] = useState<AssistantStart | null>(null);
  const [detail, setDetail] = useState<AssistantChat>(NOTHING);
  const [rows, setRows] = useState<Row[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [trouble, setTrouble] = useState<Trouble | null>(null);
  const gone = useRef(new AbortController());

  const load = useCallback(async (id: string) => {
    const next = await callAssistant<AssistantChat>(app, org, `chats/${encodeURIComponent(id)}`);
    if (!gone.current.signal.aborted) setDetail(next);
  }, [app, org]);

  /** Everything the person does here: one at a time, and what goes wrong is said above the question. */
  const act = async (what: () => Promise<unknown>) => {
    setBusy(true);
    setTrouble(null);
    try {
      await what();
    } catch (err) {
      setTrouble(troubleOf(err));
    }
    setBusy(false);
  };

  useEffect(() => {
    gone.current = new AbortController();
    const { signal } = gone.current;
    void act(async () => {
      const [first] = await Promise.all([callAssistant<AssistantStart>(app, org, 'start'), chat ? load(chat) : null]);
      if (signal.aborted) return;
      setStart(first);
      onName(first.name);
    });
    return () => gone.current.abort();
    // Read once, when the drawer opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const thinking = detail.messages.find((m) => m.status === 'thinking');
  usePolling(() => load(chat!), { intervalMs: 2000, enabled: !!chat && !!thinking });

  const stopped = !start || start.shut !== null || busy || !!thinking || !text.trim();
  const send = () => {
    if (stopped) return;
    const question = text.trim();
    void act(async () => {
      const found = await recordsFor(session, org, question, gone.current.signal);
      const asked = await askAssistant(app, org, question, chat, page, found);
      setRows(found);
      setText('');
      onChat(asked.chat);
      await load(asked.chat);
    });
  };
  const fresh = () => {
    onChat(null);
    setDetail(NOTHING);
    setRows([]);
    setTrouble(null);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'Enter' || e.shiftKey) return;
    e.preventDefault();
    send();
  };
  const post = (part: string, body?: unknown) => void act(async () => {
    await callAssistant(app, org, part, { method: 'POST', body });
    await load(chat!);
  });

  return (
    <Stack spacing={2}>
      <Stack spacing={1.5} role="log" aria-label={t('Chat')} aria-live="polite">
        {!start && !trouble && <CircularProgress size={20} aria-label={t('Loading')} />}
        {start && detail.messages.length === 0 && <Said who={start.name}>{start.greeting}</Said>}
        {start && detail.messages.map((m) => (
          <Stack key={m.id} spacing={1.5}>
            <Said who={t('You')} mine>{m.question}</Said>
            <Answer message={m} name={start.name} onStop={() => post(`questions/${encodeURIComponent(m.id)}/stop`)} />
            {detail.actions.filter((a) => a.message === m.id).map((a) => (
              <Proposal key={a.id} action={a} busy={busy} onDecide={(yes) => post(`actions/${encodeURIComponent(a.id)}/decide`, { approve: yes })} />
            ))}
          </Stack>
        ))}
        {!thinking && <Found rows={rows} />}
      </Stack>
      {start?.shut && <Alert severity="warning">{start.shut}</Alert>}
      {trouble && (
        <Alert severity="error" action={trouble.limit && <Button color="inherit" size="small" href={assistantPage(app, org, 'limits')}>{t('My AI usage')}</Button>}>{trouble.text}</Alert>
      )}
      <TextField
        label={t('Your question')} value={text} multiline minRows={2} maxRows={8} disabled={!start || start.shut !== null} onChange={(e) => setText(e.target.value)} onKeyDown={onKeyDown}
        helperText={t('It reads only what you may see yourself. Enter sends.')} slotProps={{ htmlInput: { maxLength: LONGEST } }}
      />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Button variant="contained" disabled={stopped} onClick={send}>{t('Ask')}</Button>
        {busy && start && !thinking && <Typography variant="body2" color="text.secondary" role="status">{t('Working on it…')}</Typography>}
        {chat && !busy && <Button color="inherit" onClick={fresh}>{t('New chat')}</Button>}
        <Box sx={{ flexGrow: 1 }} />
        <Link href={assistantPage(app, org, chat ? `assistant?chat=${encodeURIComponent(chat)}` : 'assistant')} variant="body2">{t('Open in the AI portal')}</Link>
      </Stack>
    </Stack>
  );
}

type Props = Readonly<{ session: Session; org: SessionOrg; portalName: string; section?: string }>;

/** The header's button to ask the AI portal's assistant, with a drawer to talk to it without leaving the page. */
export function AskAssistant({ session, org, portalName, section }: Props) {
  const [open, setOpen] = useState(false);
  const [chat, setChat] = useState<string | null>(null);
  const [name, setName] = useState('');
  const app = assistantApp(session, org);
  if (!app) return null;
  return (
    <>
      <Tooltip title={t('Ask the assistant')}>
        <IconButton aria-label={t('Ask the assistant')} aria-haspopup="dialog" onClick={() => setOpen(true)}><AutoAwesome fontSize="small" /></IconButton>
      </Tooltip>
      {open && (
        <DetailDrawer open onClose={() => setOpen(false)} title={name || t('Assistant')} subtitle={t('Only you can read your chats.')} width={480}>
          <Panel app={app} session={session} org={org} page={[portalName, section].filter(Boolean).join(' › ')} chat={chat} onChat={setChat} onName={setName} />
        </DetailDrawer>
      )}
    </>
  );
}
