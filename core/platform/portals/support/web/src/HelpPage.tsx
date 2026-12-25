/**
 * An organization's public help page (`/help/<org>`): its FAQs with a search, categories and who they are for; its
 * published articles; and three forms for anyone: ask a question, report a problem, ask for a call. Settings can add
 * live chat, the link to one's own tickets and the urgent-help form. Open only while the switch in Settings is on.
 * `?tab=chat` opens a tab at once; the chat button adds `from`, the page it was pressed on.
 */
import {
  ApiError, Empty, Form, formatDateTime, FormSelect, FormSubmit, FormText, Loading, Problem, request, useApi, useDebounced, useSchemaForm, withQuery,
} from '@dashapp/platform-ui';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Option } from './common.tsx';
import { FormFiles, keysOf, type VisitorFile } from './files.tsx';
import { LearningFeed } from './LearningFeed.tsx';
import { Trap } from './publicKit.tsx';
import { callbackSchema, myTicketsSchema, questionSchema, urgentSchema, visitorProblemSchema, withSum } from './schemas.ts';
import { VisitorChat } from './VisitorChat.tsx';

type Extra = 'chat' | 'tickets' | 'sos' | 'learnings';
type Info = { org: string; extras: Extra[]; chatWelcome: string; chatAway?: string | null; sum?: boolean; files: { maxMb: number; screenshots: number }; problem: { categories: Option[]; question: string; hint: string; minLength: number } };
type Faqs = { items: Array<{ id: string; question: string; answer: string; topic: string | null }>; categories: Option[]; audiences: Option[] };
type Articles = { items: Array<{ id: string; title: string; category: string | null; updatedAt: string }> };
type Article = { title: string; body: string | null; updatedAt: string };
type Place = 'faqs' | 'articles' | 'question' | 'problem' | 'callback' | Extra;
const EXTRAS: Array<{ value: Extra; label: string }> = [
  { value: 'chat', label: 'Live chat' },
  { value: 'tickets', label: 'My tickets' },
  { value: 'sos', label: 'Urgent help' },
  { value: 'learnings', label: 'Learning videos' },
];

/** What the page's address asks for: the tab to open, and the page the chat button was pressed on. */
function asked() {
  const params = new URLSearchParams(window.location.search);
  const from = params.get('from') ?? '';
  return { tab: params.get('tab'), from: /^https?:\/\//.test(from) ? from.slice(0, 500) : '' };
}

const query = (path: string, values: Record<string, string>) =>
  withQuery(path, new URLSearchParams(Object.entries(values).filter(([, v]) => v)).toString());

export function HelpPage({ org }: Readonly<{ org: string }>) {
  const base = `/api/public/o/${encodeURIComponent(org)}/support`;
  const info = useApi<Info>(base);
  const [{ tab, from }] = useState(asked);
  const [picked, setPlace] = useState<Place | null>(null);
  if (info.error) {
    return info.error instanceof ApiError && info.error.status === 404 ? <Alert severity="info">This help page is not open.</Alert> : <Problem error={info.error} retry={info.reload} />;
  }
  if (!info.data) return <Loading />;
  const { problem, extras, chatWelcome, chatAway, files } = info.data;
  const sum = info.data.sum ? `${base}/sum` : undefined;
  const offered = EXTRAS.filter((e) => extras.includes(e.value));
  const place = picked ?? offered.find((e) => e.value === tab)?.value ?? 'faqs';
  return (
    <Stack spacing={2}>
      <Typography variant="h5" component="h1">{info.data.org} help</Typography>
      <Tabs value={place} onChange={(_, p: Place) => setPlace(p)} variant="scrollable" aria-label="Help">
        <Tab value="faqs" label="FAQs" />
        <Tab value="articles" label="Articles" />
        <Tab value="question" label="Ask a question" />
        <Tab value="problem" label="Report a problem" />
        <Tab value="callback" label="Get a call" />
        {offered.map((e) => <Tab key={e.value} value={e.value} label={e.label} />)}
      </Tabs>
      {place === 'faqs' && <FaqList base={base} onAsk={() => setPlace('question')} />}
      {place === 'articles' && <ArticleList base={base} />}
      {place === 'question' && (
        <SendForm
          key="question"
          path={`${base}/questions`}
          sum={sum}
          schema={questionSchema}
          fields={[{ key: 'question', label: 'Your question', lines: 3 }, { key: 'email', label: 'Email, for the answer' }]}
          submitLabel="Send question"
        />
      )}
      {place === 'problem' && (
        <SendForm
          key="problem"
          path={`${base}/problems`}
          sum={sum}
          intro={problem.question}
          schema={visitorProblemSchema(problem.minLength)}
          fields={[
            { key: 'reporter', label: 'Your name' },
            { key: 'email', label: 'Email' },
            { key: 'category', label: 'What is it about', options: problem.categories },
            { key: 'message', label: 'What happened', lines: 4, help: problem.hint },
          ]}
          submitLabel="Send report"
          files={files.screenshots > 0 && <FormFiles base={base} purpose="problem" label="Add screenshots" hint={`Up to ${files.screenshots}, ${files.maxMb} MB each.`} most={files.screenshots} maxMb={files.maxMb} />}
        />
      )}
      {place === 'callback' && (
        <SendForm
          key="callback"
          path={`${base}/callbacks`}
          sum={sum}
          schema={callbackSchema}
          fields={[
            { key: 'name', label: 'Your name' },
            { key: 'phone', label: 'Phone' },
            { key: 'email', label: 'Email (optional)' },
            { key: 'preferredTime', label: 'Best time (optional)', type: 'datetime-local' },
            { key: 'reason', label: 'What is it about', lines: 2 },
          ]}
          submitLabel="Ask for a call"
        />
      )}
      {place === 'chat' && <VisitorChat org={org} base={base} welcome={chatWelcome} away={chatAway} from={from} maxMb={files.maxMb} />}
      {place === 'tickets' && (
        <SendForm
          key="tickets"
          path={`${base}/tickets/link`}
          intro="We will email you a link that opens your tickets. Use the address you wrote to us from."
          schema={myTicketsSchema}
          fields={[{ key: 'email', label: 'Your email' }]}
          submitLabel="Email me the link"
        />
      )}
      {place === 'learnings' && <LearningFeed base={base} />}
      {place === 'sos' && <UrgentForm base={base} maxMb={files.maxMb} />}
    </Stack>
  );
}

const URGENT_PICTURES = 5;
type Spot = { latitude: number; longitude: number };

/** Urgent help: how to reach the person first, and where they are when they choose to say it. */
function UrgentForm({ base, maxMb }: Readonly<{ base: string; maxMb: number }>) {
  const [spot, setSpot] = useState<Spot | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const locate = () => {
    const no = () => setNote('Your browser did not share your location. Please write where you are.');
    setNote(null);
    if (!navigator.geolocation) {
      no();
      return;
    }
    navigator.geolocation.getCurrentPosition(({ coords }) => setSpot({ latitude: coords.latitude, longitude: coords.longitude }), no, { enableHighAccuracy: true, timeout: 15_000 });
  };
  return (
    <SendForm
      path={`${base}/sos`}
      intro="This alerts our team at once. If someone is in danger, call your local emergency number first."
      schema={urgentSchema}
      fields={[
        { key: 'phone', label: 'Phone' },
        { key: 'name', label: 'Your name (optional)' },
        { key: 'email', label: 'Email (optional)' },
        { key: 'message', label: 'What is happening (optional)', lines: 2 },
        { key: 'place', label: 'Where you are (optional)' },
      ]}
      more={spot ?? undefined}
      submitLabel="Send the alert"
      files={<FormFiles base={base} purpose="sos" label="Add pictures" hint="Optional. The alert does not wait for a picture that is still being sent." most={URGENT_PICTURES} maxMb={maxMb} />}
    >
      {spot ? (
        <Alert severity="info" action={<Button size="small" color="inherit" onClick={() => setSpot(null)}>Take it off</Button>}>Your location goes with the alert.</Alert>
      ) : <Box><Button size="small" onClick={locate}>Add my location</Button></Box>}
      {note && <Alert severity="warning">{note}</Alert>}
    </SendForm>
  );
}

function FaqList({ base, onAsk }: Readonly<{ base: string; onAsk: () => void }>) {
  const [q, setQ] = useState('');
  const [audience, setAudience] = useState('');
  const [category, setCategory] = useState('');
  const list = useApi<Faqs>(query(`${base}/faqs`, { q: useDebounced(q), audience, category }));
  const data = list.data;
  return (
    <Stack spacing={1.5}>
      <TextField label="Search the FAQs" value={q} onChange={(e) => setQ(e.target.value)} size="small" fullWidth />
      {data && data.audiences.length > 0 && <Choices label="For" all="Everyone" options={data.audiences} value={audience} onChange={(v) => { setAudience(v); setCategory(''); }} />}
      {data && (data.categories.length > 1 || category) && <Choices label="Categories" all="All" options={data.categories} value={category} onChange={setCategory} />}
      {list.error ? <Problem error={list.error} retry={list.reload} /> : !data ? <Loading /> : data.items.length === 0 ? <Empty>No FAQs match.</Empty> : (
        <Box>
          {data.items.map((f) => (
            <Accordion key={f.id} disableGutters variant="outlined">
              <AccordionSummary expandIcon={<ExpandMore />}>
                <Box>
                  {f.topic && <Typography variant="caption" color="text.secondary">{f.topic}</Typography>}
                  <Typography variant="body1">{f.question}</Typography>
                </Box>
              </AccordionSummary>
              <AccordionDetails><Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{f.answer}</Typography></AccordionDetails>
            </Accordion>
          ))}
        </Box>
      )}
      <Box><Button size="small" onClick={onAsk}>Not answered here? Ask us</Button></Box>
    </Stack>
  );
}

function Choices({ label, all, options, value, onChange }: Readonly<{ label: string; all: string; options: Option[]; value: string; onChange: (value: string) => void }>) {
  return (
    <Stack direction="row" spacing={1} role="group" aria-label={label} sx={{ flexWrap: 'wrap' }}>
      {[{ value: '', label: all }, ...options].map((o) => (
        <Chip key={o.value} label={o.label} size="small" variant={o.value === value ? 'filled' : 'outlined'} aria-pressed={o.value === value} onClick={() => onChange(o.value)} />
      ))}
    </Stack>
  );
}

function ArticleList({ base }: Readonly<{ base: string }>) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState<string | null>(null);
  const list = useApi<Articles>(query(`${base}/articles`, { q: useDebounced(q) }));
  if (open) return <ArticleView path={`${base}/articles/${encodeURIComponent(open)}`} onBack={() => setOpen(null)} />;
  return (
    <Stack spacing={1.5}>
      <TextField label="Search the articles" value={q} onChange={(e) => setQ(e.target.value)} size="small" fullWidth />
      {list.error ? <Problem error={list.error} retry={list.reload} /> : !list.data ? <Loading /> : list.data.items.length === 0 ? <Empty>No articles match.</Empty> : (
        <List aria-label="Articles">
          {list.data.items.map((a) => (
            <ListItem key={a.id} disablePadding>
              <ListItemButton onClick={() => setOpen(a.id)}>
                <ListItemText primary={a.title} secondary={a.category} />
              </ListItemButton>
            </ListItem>
          ))}
        </List>
      )}
    </Stack>
  );
}

function ArticleView({ path, onBack }: Readonly<{ path: string; onBack: () => void }>) {
  const loaded = useApi<Article>(path);
  return (
    <Stack spacing={1.5}>
      <Box><Button size="small" onClick={onBack}>← All articles</Button></Box>
      {loaded.error ? <Problem error={loaded.error} retry={loaded.reload} /> : !loaded.data ? <Loading /> : (
        <>
          <Typography variant="h6" component="h2">{loaded.data.title}</Typography>
          <Typography variant="caption" color="text.secondary">Updated {formatDateTime(loaded.data.updatedAt)}</Typography>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{loaded.data.body}</Typography>
        </>
      )}
    </Stack>
  );
}

type Field = { key: string; label: string; lines?: number; type?: string; options?: Option[]; help?: string };

/** A form anyone can send: checked here and by the server, then a thank-you with its reference. */
function SendForm({ path, sum, intro, schema, fields, submitLabel, more, files, children }: Readonly<{
  path: string;
  /** Where a sum to answer comes from, when Settings ask one. Each is good for one try. */
  sum?: string;
  intro?: string;
  schema: Parameters<typeof useSchemaForm>[0];
  fields: Field[];
  submitLabel: string;
  /** Sent with the form's values, such as a location. */
  more?: object;
  /** The box for files (`FormFiles`), for a form that takes them. */
  files?: ReactNode;
  children?: ReactNode;
}>) {
  const [done, setDone] = useState<{ message: string; reference?: string } | null>(null);
  const asked = useApi<{ id: string; question: string }>(sum ?? null);
  const form = useSchemaForm(sum ? withSum(schema as Parameters<typeof withSum>[0]) : schema, {
    defaultValues: { ...Object.fromEntries([...fields.map((f) => f.key), 'website', ...(sum ? ['sumAnswer'] : [])].map((key) => [key, ''])), files: [] as VisitorFile[] },
    onSubmit: async ({ preferredTime: time, files: added, ...values }) => {
      const body = { ...values, ...(sum ? { sum: asked.data?.id } : {}), ...(added?.length ? { files: keysOf(added) } : {}), ...more, ...(time ? { preferredTime: new Date(time).toISOString() } : {}) };
      try {
        setDone(await request(path, { method: 'POST', body }));
      } catch (e) {
        if (sum) {
          form.setValue('sumAnswer' as 'files', '' as never);
          asked.reload();
        }
        throw e;
      }
    },
  });

  if (done) return <Alert severity="success">{done.message}{done.reference ? ` Your reference is ${done.reference}.` : ''}</Alert>;
  return (
    <Form form={form} label={submitLabel} spacing={1.5}>
      {intro && <Typography variant="body2">{intro}</Typography>}
      {fields.map(({ key, label, lines, type, options, help }) => options
        ? <FormSelect key={key} name={key} label={label} size="small" options={options} />
        : <FormText key={key} name={key} label={label} size="small" type={type} slotProps={type ? { inputLabel: { shrink: true } } : undefined} multiline={Boolean(lines)} minRows={lines} hint={help} />)}
      {files}
      {children}
      {sum && (asked.error
        ? <Problem error={asked.error} retry={asked.reload} />
        : <FormText name="sumAnswer" label={asked.data?.question ?? 'One moment…'} size="small" autoComplete="off" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />)}
      <Trap />
      <Box><FormSubmit busyLabel="Sending…">{submitLabel}</FormSubmit></Box>
    </Form>
  );
}
