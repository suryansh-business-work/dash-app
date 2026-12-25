/**
 * Outside sources: mail, chat, code and tools of other servers that Intel reads through the organization's connections
 * in Integrations. Owners and admins add one, say how often it is read and who finds what it read, read it now and see
 * how the last readings went.
 */
import {
  Card, Empty, FormDialog, FormSelect, FormText, Loading, Problem, SectionHeader, StatusChip, useApi, useConfirm, usePortal, useSchemaForm, y, type Tone, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import LinearProgress from '@mui/material/LinearProgress';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import {
  channelsPath, deleteOutside, outsidePath, readOutside, saveOutside, switchOutside,
  type Channels, type OutsideKind, type OutsideList, type OutsideSource, type OutsideStatus,
} from './api.ts';
import { count, useAct, when, type Option } from './common.tsx';

const STATUS: Record<OutsideStatus, { label: string; tone: Tone }> = {
  idle: { label: 'Not read yet', tone: 'neutral' },
  waiting: { label: 'Waiting', tone: 'info' },
  syncing: { label: 'Reading', tone: 'info' },
  done: { label: 'Up to date', tone: 'good' },
  failed: { label: 'Failed', tone: 'bad' },
};
const EVERY: Option[] = [
  { value: '0', label: 'Only when I ask' },
  { value: '1', label: 'Every hour' },
  { value: '6', label: 'Every 6 hours' },
  { value: '24', label: 'Every day' },
  { value: '168', label: 'Every week' },
];
const SHARED: Option[] = [
  { value: 'admins', label: 'Owners and admins' },
  { value: 'everyone', label: 'Everyone who can ask Intel' },
];
const TARGET: Record<OutsideKind, { label: string; hint: string; wrong: string }> = {
  gmail: { label: 'Words to search for', hint: 'Like label:inbox newer_than:7d. The newest 30 mails are read.', wrong: 'Write the words to search for.' },
  slack: { label: 'Channel', hint: 'Public channels of the connected workspace. The newest messages are read.', wrong: 'Choose the channel.' },
  'github-issues': { label: 'Repository', hint: 'Like dashapp-cloud/platform. Open issues and pull requests are read.', wrong: 'Write the repository like dashapp-cloud/platform.' },
  'github-readme': { label: 'Repository', hint: 'Like dashapp-cloud/platform.', wrong: 'Write the repository like dashapp-cloud/platform.' },
  mcp: { label: 'Tool', hint: 'The name of one reading tool of the server. Tools that change things are never called.', wrong: 'Write the name of the tool.' },
};
const REPO = /^[\w.-]+\/[\w.-]+$/;
const isObject = (text: string) => {
  try {
    const v: unknown = JSON.parse(text);
    return typeof v === 'object' && v !== null && !Array.isArray(v);
  } catch {
    return false;
  }
};

const SOURCE = y.object({
  kind: y.string<OutsideKind>().required('Choose what to read.'),
  name: y.string().trim().required('Give it a name of at least 2 characters.').min(2, 'Give it a name of at least 2 characters.').max(60, 'Use at most 60 characters.'),
  connection: y.string().trim().default('').max(40, 'That is not the id of a connection.').matches(/^[\w-]*$/, 'That is not the id of a connection.'),
  target: y.string().trim().default('').when('kind', ([kind], s) => {
    const k = kind as OutsideKind;
    const base = s.required(TARGET[k].wrong).max(200, 'Use at most 200 characters.');
    return k === 'github-issues' || k === 'github-readme' ? base.matches(REPO, TARGET[k].wrong) : base;
  }),
  arguments: y.string().trim().default('').max(2000, 'Use at most 2000 characters.').test('json', 'Write the arguments as a JSON object, like {"limit": 20}.', (v) => v === '' || isObject(v)),
  everyHours: y.string().required('Choose how often it is read.'),
  shared: y.string().required('Choose who finds it.'),
});

const dayText = (hours: number) => EVERY.find((o) => o.value === String(hours))?.label ?? 'Only when I ask';

function SourceForm({ source, kinds, onClose, onSaved }: Readonly<{ source: OutsideSource | null; kinds: OutsideList['kinds']; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(SOURCE, {
    defaultValues: {
      kind: source?.kind ?? kinds[0].id, name: source?.name ?? '', connection: source?.connection ?? '', target: source?.target ?? '',
      arguments: source?.arguments ?? '', everyHours: String(source?.everyHours ?? 24), shared: source?.shared ?? 'admins',
    },
    onSubmit: async (v) => {
      await saveOutside(org.slug, source?.id ?? null, { ...v, kind: v.kind as OutsideKind, everyHours: Number(v.everyHours), shared: v.shared as OutsideSource['shared'] });
      onSaved();
    },
  });
  const [kind, connection] = form.watch(['kind', 'connection']);
  const k = kind as OutsideKind;
  const channels = useApi<Channels>(k === 'slack' ? channelsPath(org.slug, connection) : null);
  const choices: Option[] = (channels.data?.channels ?? []).map((c) => ({ value: c.id, label: `#${c.name}` }));
  // A channel that was chosen before still shows, even when the list does not have it (any more).
  const target = form.watch('target');
  if (k === 'slack' && target && !choices.some((c) => c.value === target)) choices.unshift({ value: target, label: target });
  return (
    <FormDialog title={source ? 'Change the source' : 'Add an outside source'} maxWidth="sm" onClose={onClose} submitLabel="Save" form={form}>
      <FormSelect name="kind" label="What to read" options={kinds.map((o) => ({ value: o.id, label: o.label }))} disabled={source !== null} hint={kinds.find((o) => o.id === kind)?.hint} />
      <FormText name="name" label="Name" autoFocus />
      {k === 'slack' ? (
        <>
          <FormSelect name="target" label={TARGET.slack.label} options={choices} none="Choose a channel" hint={TARGET.slack.hint} />
          {channels.error && <Alert severity="warning">{channels.error.message}</Alert>}
        </>
      ) : (
        <FormText name="target" label={TARGET[k].label} hint={TARGET[k].hint} />
      )}
      <FormSelect name="everyHours" label="How often" options={EVERY} />
      <FormSelect name="shared" label="Who finds what was read" options={SHARED} />
      <MoreFields title={t('More options')} defaultExpanded={Boolean(source?.connection || source?.arguments)}>
        <Stack spacing={2}>
          <FormText name="connection" label="Connection" hint="The id of the connection in Integrations. Leave it empty to use the one chosen there." />
          {k === 'mcp' && <FormText name="arguments" label="Arguments" multiline minRows={2} hint={'A JSON object, like {"limit": 20}. Leave it empty for none.'} />}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Runs({ source }: Readonly<{ source: OutsideSource }>) {
  if (source.runs.length === 0) return null;
  return (
    <Box component="ul" aria-label={`Readings of ${source.name}`} sx={{ m: 0, mt: 1, pl: 2.5 }}>
      {source.runs.map((r) => (
        <Typography key={r.at} component="li" variant="caption" color={r.error ? 'error' : 'text.secondary'}>
          {when(r.at)}: {r.error ? `failed (${r.error})` : `${count(r.count, 'record', 'records')} in ${r.seconds} s`}
        </Typography>
      ))}
    </Box>
  );
}

function SourceCard({ source, onChange, onEdit }: Readonly<{ source: OutsideSource; onChange: () => void; onEdit: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const running = source.status === 'waiting' || source.status === 'syncing';
  const state = source.on ? STATUS[source.status] : { label: 'Switched off', tone: 'neutral' as Tone };
  const run = async (change: () => Promise<unknown>, done?: string) => {
    if (await act(change, done)) onChange();
  };
  const remove = async () => {
    const yes = await confirm({ title: `Delete ${source.name}?`, message: 'Everything it read is taken out of Intel. The mail, messages or pages themselves are not touched.', confirmLabel: 'Delete', destructive: true });
    if (yes) await run(() => deleteOutside(org.slug, source.id), `${source.name} was deleted.`);
  };
  return (
    <Card
      title={source.name}
      action={<Switch checked={source.on} disabled={busy} slotProps={{ input: { 'aria-label': `${source.name} is read` } }} onChange={(e) => void run(() => switchOutside(org.slug, source.id, e.target.checked))} />}
    >
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5, alignItems: 'center', mb: 1 }}>
        <StatusChip label={state.label} tone={state.tone} />
        <StatusChip label={source.shared === 'everyone' ? 'Everyone finds it' : 'Owners and admins find it'} />
      </Stack>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{source.target}</Typography>
      <Typography variant="caption" color="text.secondary" component="div">
        {dayText(source.everyHours)}. {source.doneAt ? `Last read ${when(source.doneAt)}, ${count(source.count, 'record', 'records')}.` : 'Not read yet.'}
      </Typography>
      {running && <LinearProgress aria-label={`${source.name} is being read`} sx={{ my: 1 }} />}
      {source.error && <Alert severity="error" sx={{ my: 1 }}>{source.error}</Alert>}
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mt: 1 }}>
        <Button size="small" variant="outlined" color="inherit" disabled={busy || running || !source.on} onClick={() => void run(() => readOutside(org.slug, source.id), `${source.name} is being read.`)}>Read now</Button>
        <Button size="small" color="inherit" disabled={busy} onClick={onEdit}>{`Change ${source.name}`}</Button>
        <Button size="small" color="inherit" disabled={busy} onClick={() => void remove()}>{`Delete ${source.name}`}</Button>
      </Stack>
      <Runs source={source} />
    </Card>
  );
}

export function Outside({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const list = useApi<OutsideList>(outsidePath(org.slug));
  const [editing, setEditing] = useState<{ source: OutsideSource | null } | null>(null);
  const { data, reload } = list;
  const running = data?.sources.some((s) => s.status === 'waiting' || s.status === 'syncing') ?? false;
  useEffect(() => {
    if (!running) return undefined;
    const timer = setInterval(reload, 2_000);
    return () => clearInterval(timer);
  }, [running, reload]);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Intel can also read mail, chat messages, code and the answers of tools of other servers. It does so through the connections in Integrations and holds no key itself."
        actions={data && <Button variant="contained" onClick={() => setEditing({ source: null })}>Add a source</Button>}
      />
      {list.error && <Problem error={list.error} retry={reload} />}
      {!data && list.loading && <Loading />}
      {data && !data.events && <Alert severity="warning">This portal runs without events, so it cannot ask Integrations to read.</Alert>}
      {data && data.sources.length === 0 && (
        <Empty>
          Nothing outside is read yet. Connect Gmail, Slack, GitHub or an MCP server under Integrations, then add it here.
        </Empty>
      )}
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(320px, 100%), 1fr))' }}>
        {data?.sources.map((s) => <SourceCard key={s.id} source={s} onChange={reload} onEdit={() => setEditing({ source: s })} />)}
      </Box>
      {editing && data && (
        <SourceForm
          key={editing.source?.id ?? 'new'} source={editing.source} kinds={data.kinds} onClose={() => setEditing(null)}
          onSaved={() => { setEditing(null); reload(); }}
        />
      )}
    </Stack>
  );
}
