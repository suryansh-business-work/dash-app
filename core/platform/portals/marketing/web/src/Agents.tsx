/** Agents: what each works for and when, letting one work now, and the drafts they leave for a person to change and approve. */
import {
  Card, formatDateTime, FormCheckboxes, FormDateTime, FormDialog, FormNumber, FormSelect, FormSwitch, FormText, KeyValues, SectionHeader, sectionPath, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import {
  AGENT_CAN, agentsPath, DAYS, draftsPath, editDraft, removeAgent, runAgent, saveAgent, type Agent, type AgentDraft, type AgentList, type AgentValues,
} from './agentApi.ts';
import { choices, Empty, FormRecord, HOURS, instant, Loading, localInput, NETWORKS, networkName, plural, Problem, Status, useRun } from './common.tsx';
import { agentSchema, draftSchema } from './schemas.ts';

const KINDS: Record<string, string> = { idea: 'Idea', post: 'Post', reply: 'Answer', email: 'Email', task: 'Task' };
const DECISIONS: Array<[string, string]> = [['waiting', 'Waiting for a decision'], ['done', 'Approved'], ['left', 'Left out']];
const BLANK: AgentValues = { name: '', goal: '', can: [], networks: [], audience: '', most: 3, days: [], hour: 9, on: false, reviewer: '' };
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } } as const;

const schedule = (a: Agent): string => (a.days.length === 0 ? 'Only when you run it' : `${a.days.map((d) => DAYS[d]![1]).join(', ')} at ${a.hour}:00`);
const mayDo = (a: Agent): string => AGENT_CAN.filter(([key]) => a.can.includes(key)).map(([, label]) => label).join(', ');

export function Agents({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [status, setStatus] = useState('waiting');
  const agents = useApi<AgentList>(agentsPath(org.slug));
  const drafts = useApi<{ items: AgentDraft[] }>(draftsPath(org.slug, status));
  const reload = () => {
    agents.reload();
    drafts.reload();
  };
  return (
    <Stack spacing={4}>
      <SectionHeader title={title} description="An agent works for a goal on the days you pick. It only leaves drafts: a person reads, changes and approves each one before anything goes out." />
      {agents.loading && !agents.data && <Loading />}
      {agents.error && !agents.data && <Problem error={agents.error} retry={agents.reload} />}
      {agents.data && (
        <>
          <Team list={agents.data} reload={reload} />
          <Drafts agents={agents.data} status={status} onStatus={setStatus} drafts={drafts} />
        </>
      )}
    </Stack>
  );
}

function Team({ list, reload }: Readonly<{ list: AgentList; reload: () => void }>) {
  const { org } = usePortal();
  const [editing, setEditing] = useState<Agent | 'new' | null>(null);
  const [busy, run] = useRun();
  const confirm = useConfirm();
  const { manager, items } = list;
  const start = async (a: Agent) => {
    if (await run(() => runAgent(org.slug, a.id), `${a.name} is at work. What it drafts shows below in a moment.`)) reload();
  };
  const take = async (a: Agent) => {
    if (!(await confirm({ title: 'Delete this agent?', message: `${a.name} is deleted. What still waits of it is left out; what was approved stays.`, confirmLabel: 'Delete', destructive: true }))) return;
    if (await run(() => removeAgent(org.slug, a.id), 'Deleted.')) reload();
  };
  return (
    <Stack spacing={3}>
      {manager && <div><Button variant="contained" onClick={() => setEditing('new')}>New agent</Button></div>}
      {items.length === 0 && <Empty>No agents yet. An agent looks at what you have and leaves drafts for you to approve.</Empty>}
      {items.map((a) => (
        <Card key={a.id} title={a.name} action={<Status value={a.on ? 'active' : 'paused'} />}>
          <Stack spacing={2.5}>
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{a.goal}</Typography>
            <KeyValues
              columns={3}
              items={[
                ['May do', mayDo(a)],
                ['Works', schedule(a)],
                ['Works next', a.next && formatDateTime(a.next)],
                ['Last run', a.lastRun && <><Status value={a.lastRun.status} /> {formatDateTime(a.lastRun.startedAt)}</>],
                ['Drafts waiting', plural(a.waiting, 'draft', 'drafts')],
                ['Decided by', a.reviewer || 'Any owner or admin'],
              ]}
            />
            {manager && (
              <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
                <Button variant="contained" disabled={busy} onClick={() => void start(a)}>Run now</Button>
                <Button onClick={() => setEditing(a)}>Edit</Button>
                <Button color="error" disabled={busy} onClick={() => void take(a)}>Delete</Button>
              </Stack>
            )}
          </Stack>
        </Card>
      ))}
      {editing && (
        <AgentDialog
          agent={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </Stack>
  );
}

function AgentDialog({ agent, onClose, onDone }: Readonly<{ agent: Agent | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const from = agent ?? BLANK;
  const form = useSchemaForm(agentSchema, {
    defaultValues: {
      name: from.name, goal: from.goal, can: from.can, networks: from.networks, audience: from.audience, most: String(from.most), days: from.days.map(String), hour: String(from.hour), on: from.on, reviewer: from.reviewer,
    },
    onSubmit: async ({ days, ...values }) => {
      await saveAgent(org.slug, agent, { ...values, days: days.map(Number) });
      onDone();
    },
  });
  const can = form.watch('can') as string[];
  return (
    <FormDialog title={agent ? `Edit ${agent.name}` : 'New agent'} submitLabel={agent ? 'Save' : 'Create agent'} maxWidth="md" onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
      <FormText name="goal" label="What it works for" hint="For example: more bookings for the evening classes." multiline minRows={3} />
      <FormCheckboxes name="can" label="What it may do" options={choices(AGENT_CAN)} />
      <FormCheckboxes name="networks" label="Networks of its posts and answers" options={choices(NETWORKS)} hint="Needed when it writes posts or answers." />
      {can.includes('email') && <FormRecord name="audience" module="audiences" label="Who its emails are for" hint="The audience list of the campaigns it drafts." />}
      <MoreFields title={t('Schedule')}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            <FormNumber name="most" label="Most drafts of each kind in one run" hint="1 to 10." />
            <FormSelect name="hour" label="Starts at" options={HOURS} hint="The hour on your organization's clock." />
          </Box>
          <FormCheckboxes name="days" label="Days it works" options={choices(DAYS)} hint="Leave them all empty for an agent that only works when you run it." />
          <FormSwitch name="on" label="Works by itself on those days" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <FormText name="reviewer" label="Who decides its drafts" hint="An email address. Empty means any owner or admin." />
      </MoreFields>
    </FormDialog>
  );
}

function Drafts({ agents, status, onStatus, drafts }: Readonly<{ agents: AgentList; status: string; onStatus: (status: string) => void; drafts: ReturnType<typeof useApi<{ items: AgentDraft[] }>> }>) {
  const { org } = usePortal();
  const [editing, setEditing] = useState<AgentDraft | null>(null);
  const named = (id: string) => agents.items.find((a) => a.id === id)?.name ?? 'An agent that was removed';
  return (
    <Stack spacing={2.5}>
      <Stack direction="row" spacing={2} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>What the agents drafted</Typography>
        <TextField select label="Drafts" value={status} onChange={(e) => onStatus(e.target.value)} size="small" sx={{ width: 240 }}>
          {DECISIONS.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <Button onClick={drafts.reload}>Refresh</Button>
      </Stack>
      {drafts.loading && !drafts.data && <Loading />}
      {drafts.error && !drafts.data && <Problem error={drafts.error} retry={drafts.reload} />}
      {drafts.data && drafts.data.items.length === 0 && <Empty>Nothing here. When an agent works, what it drafts shows up for you to read and approve.</Empty>}
      {drafts.data?.items.map((d) => (
        <Card key={d.id} title={d.title} action={<Status value={d.status} />}>
          <Stack spacing={2}>
            <KeyValues
              columns={3}
              items={[
                ['Kind', KINDS[d.kind] ?? d.kind],
                ['Agent', named(d.agent)],
                ['Network', networkName(d.network)],
                ['Subject', d.subject],
                ['Goes out', d.at && formatDateTime(d.at)],
                ['Answers the comment', d.about],
                [d.status === 'waiting' ? 'Changes asked for' : 'Why it was left out', d.note],
              ].filter(([, value]) => value) as Array<[string, string]>}
            />
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{d.text}</Typography>
            {status === 'waiting' && (
              <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
                {agents.manager && <Button variant="outlined" onClick={() => setEditing(d)}>{d.note ? 'Change it and ask again' : 'Edit the words'}</Button>}
                {!d.note && <Button component={Link} to={sectionPath(org.slug, 'approvals')}>Decide in Approvals</Button>}
              </Stack>
            )}
          </Stack>
        </Card>
      ))}
      {editing && (
        <DraftDialog
          draft={editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            drafts.reload();
          }}
        />
      )}
    </Stack>
  );
}

function DraftDialog({ draft, onClose, onDone }: Readonly<{ draft: AgentDraft; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(draftSchema, {
    defaultValues: { kind: draft.kind, title: draft.title, subject: draft.subject, text: draft.text, mediaUrl: draft.mediaUrl, at: localInput(draft.at) },
    onSubmit: async ({ title, subject, text, mediaUrl, at }) => {
      await editDraft(org.slug, draft.id, { title, subject, text, mediaUrl, at: instant(at) });
      onDone();
    },
  });
  return (
    <FormDialog title="Edit the words" description="Change what it wrote before somebody decides. The decision is made in Approvals." maxWidth="md" onClose={onClose} form={form}>
      <FormText name="title" label="Title" />
      {draft.kind === 'email' && <FormText name="subject" label="Subject" />}
      <FormText name="text" label="Text" multiline minRows={6} />
      {draft.kind === 'post' && (
        <Box sx={two}>
          <FormText name="mediaUrl" label="Picture or video address" hint="An https:// link." />
          <FormDateTime name="at" label="Goes out at" hint="Empty means the next free time." />
        </Box>
      )}
    </FormDialog>
  );
}
