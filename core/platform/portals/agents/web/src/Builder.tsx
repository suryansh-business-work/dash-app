/** One bot: its steps on a canvas, its settings, what keeps it from going live, a test run, and the switch. */
import {
  ApiError, Card, errorMessage, type FlowGraph, type FlowIssue, FormDialog, FormNumber, FormScope, FormSelect, FormSwitch, FormText, Loading, Problem, request, rules, StatusChip, UrlTabs,
  useApi, useConfirm, useDebounced, useFormScope, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { checkBot, discardChanges, paths, publishBot, saveBot, setBotStatus, testBot, type BotDetail, type BusinessNumber, type TestRun, type Values } from './api.ts';
import { Canvas } from './Canvas.tsx';
import { BotChip, NumbersInput, settingsOf, str, useIsAdmin, when, WordsInput, wordsRule } from './common.tsx';
import { exitsOf, stepName } from './flowKinds.tsx';
import { StartDialog } from './StartDialog.tsx';

const OUTCOME: Record<TestRun['status'], [string, 'good' | 'warn' | 'bad' | 'info']> = {
  completed: ['Finished', 'good'], waiting: ['Waits for an answer', 'warn'], handover: ['Given to a person', 'info'], failed: ['Failed', 'bad'],
};
const TEST = y.object({
  text: y.string().trim().required('Write the first message.'), name: rules.text(), phone: rules.text(),
  replies: y.array(y.string().defined()).defined().transform((_, typed: string) => typed.split('\n').map((r) => r.trim()).filter(Boolean)),
});

function TestDialog({ bot, graph, onDone, onClose }: Readonly<{ bot: string; graph: FlowGraph; onDone: (run: TestRun) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(TEST, { defaultValues: { text: '', name: '', phone: '', replies: '' }, onSubmit: async (input) => onDone(await testBot(org.slug, bot, graph, input)) });
  return (
    <FormDialog
      title="Test the bot" submitLabel="Run" busyLabel="Running…" onClose={onClose} form={form}
      description="Walks the steps as they are drawn now. Nothing is sent, waits are skipped and no model is asked."
    >
      <FormText name="text" label="First message" required />
      <FormText name="replies" label="Answers" multiline minRows={3} hint="What the person answers when the bot waits, one a line. A button is its title or its number." />
      <FormText name="name" label="Name of the contact" />
      <FormText name="phone" label="Phone of the contact" />
    </FormDialog>
  );
}

/** What a test run did, step by step, and the answers it kept. */
function TestResult({ run, graph, onClose }: Readonly<{ run: TestRun; graph: FlowGraph; onClose: () => void }>) {
  const [label, tone] = OUTCOME[run.status];
  const way = (s: TestRun['steps'][number]) => {
    const node = graph.nodes.find((n) => n.id === s.node);
    return (node && exitsOf(node).find((x) => x.id === s.exit)?.label) ?? s.exit;
  };
  return (
    <Card title="Test run" action={<><StatusChip label={label} tone={tone} /><Button size="small" color="inherit" onClick={onClose}>Close</Button></>}>
      {run.error && <Alert severity="error">{run.error}</Alert>}
      <List dense disablePadding aria-label="Steps of the test run">
        {run.steps.map((s, i) => (
          <ListItem key={`${s.node}-${i}`} disableGutters>
            <ListItemText
              primary={`${i + 1}. ${stepName(s.kind)}${s.exit && s.exit !== 'next' ? ` → ${way(s)}` : ''}`}
              secondary={s.notes.map((n, k) => <span key={k} style={{ display: 'block', overflowWrap: 'anywhere' }}>{n}</span>)}
            />
          </ListItem>
        ))}
      </List>
    </Card>
  );
}

const BOT = y.object({
  name: rules.text(200).required('Name the bot.'), description: rules.text(10_000), numbers: wordsRule, keywords: wordsRule, match: y.string().defined(),
  interrupts: y.boolean().defined(), testMode: y.boolean().defined(), testContacts: wordsRule,
  takeoverHours: y.number().nullable().default(null).min(0, 'Use 0 to 168 hours.').max(168, 'Use 0 to 168 hours.'),
});

/** When the bot answers, on which numbers and to whom. */
function SettingsFields({ numbers, readOnly }: Readonly<{ numbers: BusinessNumber[]; readOnly: boolean }>) {
  const test = useFormScope().watch('testMode');
  return (
    <Stack spacing={2} sx={{ maxWidth: 640 }}>
      <FormText name="name" label="Name" disabled={readOnly} required />
      <FormText name="description" label="What it is for" disabled={readOnly} multiline minRows={2} />
      <NumbersInput name="numbers" label="Answers on" all={numbers} disabled={readOnly} />
      <WordsInput name="keywords" label="Trigger words" disabled={readOnly} help="A message with one of these starts the bot. Without words it answers every message no other bot of the number takes." />
      <FormSelect name="match" label="A word fits when" disabled={readOnly} options={[{ value: 'contains', label: 'it is in the message' }, { value: 'exact', label: 'it is the whole message' }]} />
      <FormSwitch name="interrupts" label="Its words start it even while another bot waits for an answer" disabled={readOnly} />
      <FormSwitch name="testMode" label="Test mode: answer only the test contacts" disabled={readOnly} />
      {test && <WordsInput name="testContacts" label="Test contacts" disabled={readOnly} help="Phone numbers with their country code, like +91 98765 43210." />}
      <FormNumber name="takeoverHours" label="Quiet after a person answers (hours)" disabled={readOnly} hint="Empty: as the settings of all bots say. 0: until the chat is given back." />
    </Stack>
  );
}

function Builder({ detail, numbers, onBack }: Readonly<{ detail: BotDetail; numbers: BusinessNumber[]; onBack: () => void }>) {
  const { org } = usePortal();
  const readOnly = !useIsAdmin();
  const confirm = useConfirm();
  const [{ bot, published, draft }, setSaved] = useState(detail);
  const [graph, setGraph] = useState(detail.graph);
  const form = useSchemaForm(BOT, { defaultValues: settingsOf(detail.bot.values) });
  const [issues, setIssues] = useState<FlowIssue[]>(detail.issues);
  const [redrawn, setRedrawn] = useState(false);
  const dirty = redrawn || form.changed;
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [dialog, setDialog] = useState<'test' | 'start' | null>(null);
  const [run, setRun] = useState<TestRun | null>(null);
  const live = bot.values.status === 'live';

  // The problems follow the drawing while it changes.
  const drawn = useDebounced(dirty ? JSON.stringify({ graph, values: form.watch() }) : '', 600);
  useEffect(() => {
    if (!drawn) return undefined;
    const asking = new AbortController();
    const now = JSON.parse(drawn) as { graph: FlowGraph; values: Values };
    checkBot(org.slug, now.values, now.graph, asking.signal).then((a) => setIssues(a.issues), () => {});
    return () => asking.abort();
  }, [drawn, org.slug]);

  const act = async (what: () => Promise<string>) => {
    setBusy(true);
    setMessage(null);
    form.clearErrors();
    try {
      setMessage({ ok: true, text: await what() });
    } catch (err) {
      if (err instanceof ApiError) {
        for (const [name, text] of Object.entries(err.fields)) form.setError(name as never, { message: text });
        const found = (err.body as { issues?: FlowIssue[] } | null)?.issues;
        if (found) setIssues(found);
      }
      const fields = err instanceof ApiError ? Object.values(err.fields) : [];
      setMessage({ ok: false, text: [errorMessage(err), ...fields].join(' ') });
    } finally {
      setBusy(false);
    }
  };
  const show = (saved: BotDetail) => {
    setSaved(saved);
    setGraph(saved.graph);
    form.reset(settingsOf(saved.bot.values));
    setIssues(saved.issues);
    setRedrawn(false);
  };
  const save = async () => {
    if (!(await form.trigger(undefined, { shouldFocus: true }))) throw new Error('Check the marked fields under “When it answers”.');
    const saved = await saveBot(org.slug, bot.id, { version: bot.version, values: BOT.cast(form.getValues()), graph });
    show(saved);
    return saved;
  };
  const onSave = () => act(async () => {
    const saved = await save();
    if (saved.issues.length) return `Saved. Fix the problems before ${saved.draft ? 'you publish it' : 'it goes live'}.`;
    return saved.draft ? 'Saved. Your customers see the changes when you publish them.' : 'Saved.';
  });
  const onSwitch = () => act(async () => {
    if (dirty) await save();
    await setBotStatus(org.slug, bot.id, live ? 'paused' : 'live');
    show(await request<BotDetail>(paths.bot(org.slug, bot.id)));
    if (live) return 'The bot is paused and its runs have ended.';
    return draft ? 'The bot is live as it was published last. Your changes still wait.' : 'The bot is live.';
  });
  const onPublish = () => act(async () => {
    const { version } = (dirty ? await save() : { bot }).bot;
    const done = await publishBot(org.slug, bot.id, version);
    show(done);
    return `Version ${done.published!.version} is published.${live ? '' : ' Switch the bot on to use it.'}`;
  });
  const onDiscard = async () => {
    const sure = await confirm({ title: 'Throw the changes away?', message: 'The bot is again as it was published last. The changes since then are lost.', confirmLabel: 'Throw away', destructive: true });
    if (sure) await act(async () => { show(await discardChanges(org.slug, bot.id, bot.version)); return 'The changes are gone.'; });
  };
  const leave = async () => {
    if (!dirty || await confirm({ title: 'Leave without saving?', message: 'What you changed since the last save is lost.', confirmLabel: 'Leave', destructive: true })) onBack();
  };

  return (
    <Stack spacing={1.5}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
        <Button size="small" color="inherit" onClick={() => void leave()}>All bots</Button>
        <Typography variant="h1" sx={{ flexGrow: 1 }}>{str(bot.values.name)}</Typography>
        <BotChip status={str(bot.values.status)} />
        {published && <StatusChip label={`Version ${published.version}`} tone="neutral" />}
        {live && <Button size="small" color="inherit" onClick={() => setDialog('start')}>Start for a contact</Button>}
        <Button size="small" variant="outlined" color="inherit" onClick={() => setDialog('test')}>Test</Button>
        {!readOnly && <Button size="small" variant="outlined" color={live ? 'warning' : 'inherit'} disabled={busy} onClick={() => void onSwitch()}>{live ? 'Pause' : 'Go live'}</Button>}
        {!readOnly && draft && <Button size="small" variant="contained" disabled={busy} onClick={() => void onPublish()}>Publish</Button>}
        {!readOnly && <Button size="small" variant={draft ? 'outlined' : 'contained'} disabled={busy || !dirty} onClick={() => void onSave()}>{dirty ? 'Save' : 'Saved'}</Button>}
      </Stack>
      {draft && (
        <Alert severity="info" action={!readOnly && <Button size="small" color="inherit" disabled={busy} onClick={() => void onDiscard()}>Throw away</Button>}>
          {`These changes are not published yet (${draft.by}, ${when(draft.at)}). Your customers still talk with version ${published!.version}.`}
        </Alert>
      )}
      {readOnly && <Alert severity="info">Only owners and admins can change bots.</Alert>}
      {message && <Alert severity={message.ok ? 'success' : 'error'} onClose={() => setMessage(null)}>{message.text}</Alert>}
      {run && <TestResult run={run} graph={graph} onClose={() => setRun(null)} />}
      <UrlTabs label="Parts of the bot" items={[{ value: 'steps', label: 'Steps', count: issues.length || null }, { value: 'settings', label: 'When it answers' }]}>
        {(tab) => (tab === 'settings' ? (
          <Stack spacing={1.5}>
            {issues.filter((i) => !i.node).map((i) => <Alert key={i.message} severity="warning">{i.message}</Alert>)}
            <FormScope value={form}><SettingsFields numbers={numbers} readOnly={readOnly} /></FormScope>
          </Stack>
        ) : (
          <Canvas graph={graph} issues={issues} readOnly={readOnly} onChange={(g) => { setGraph(g); setRedrawn(true); }} />
        ))}
      </UrlTabs>
      {dialog === 'test' && <TestDialog bot={bot.id} graph={graph} onClose={() => setDialog(null)} onDone={(r) => { setRun(r); setDialog(null); }} />}
      {dialog === 'start' && <StartDialog bot={bot} onClose={() => setDialog(null)} />}
    </Stack>
  );
}

export function BotBuilder({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org } = usePortal();
  const bot = useApi<BotDetail>(paths.bot(org.slug, id));
  const numbers = useApi<{ items: BusinessNumber[] }>(paths.numbers(org.slug));
  if (bot.error) {
    return (
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Button size="small" color="inherit" onClick={onBack}>All bots</Button>
        <Problem error={bot.error} retry={bot.reload} />
      </Stack>
    );
  }
  if (!bot.data) return <Loading />;
  return <Builder detail={bot.data} numbers={numbers.data?.items ?? []} onBack={onBack} />;
}
