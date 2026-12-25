/** One Slack channel: managing it (owners and admins), and what was said in it, with the threads. */
import {
  canManage, errorMessage, FormDialog, formatDateTime, FormSwitch, FormText, notifyError, notifySuccess, notifyWarning, type PortalRecord, request, useApi, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str } from './api.ts';
import { count, Empty, Loading, Problem } from './common.tsx';
import { slackInviteSchema, slackMessageSchema, slackNameSchema, slackNewSchema, slackTopicSchema } from './schemas.ts';
import {
  changeChannel, type ChannelAction, type ChannelChange, createChannel, deleteLine, editLine, historyPath, type SlackHistory, type SlackLine,
} from './slackApi.ts';

type Done = (r: PortalRecord | null) => void;

/** A new channel in Slack itself. */
export function NewChannel({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: Done }>) {
  const { org } = usePortal();
  const form = useSchemaForm(slackNewSchema, {
    defaultValues: { name: '', topic: '', private: false },
    onSubmit: async (values) => {
      const made = await createChannel(org.slug, values);
      if (made.note) notifyWarning(made.note);
      else notifySuccess('The channel is in Slack.');
      onDone(made.record);
    },
  });
  return (
    <FormDialog title="Create a channel in Slack" description="Everybody in the workspace can see a public channel. The bot is in it from the start." submitLabel="Create" form={form} onClose={onClose}>
      <FormText name="name" label="Channel name" required hint="Without the #, e.g. team-alerts" />
      <FormText name="topic" label="Topic" hint="Shown at the top of the channel" />
      <FormSwitch name="private" label="Private channel" />
    </FormDialog>
  );
}

type DialogProps = Readonly<{ channel: PortalRecord; onClose: () => void; onDone: Done }>;

function useChange(channel: PortalRecord, action: ChannelAction, said: string, onDone: Done) {
  const { org } = usePortal();
  return async (body: ChannelChange = {}) => {
    const { record } = await changeChannel(org.slug, channel.id, action, body);
    notifySuccess(said);
    onDone(record);
  };
}

function Rename({ channel, onClose, onDone }: DialogProps) {
  const form = useSchemaForm(slackNameSchema, { defaultValues: { name: str(channel.values.name) }, onSubmit: useChange(channel, 'rename', 'Renamed in Slack.', onDone) });
  return (
    <FormDialog title="Rename the channel" description="Everybody in Slack sees the new name." submitLabel="Rename" form={form} onClose={onClose}>
      <FormText name="name" label="Channel name" required />
    </FormDialog>
  );
}

function Topic({ channel, onClose, onDone }: DialogProps) {
  const form = useSchemaForm(slackTopicSchema, { defaultValues: { topic: str(channel.values.topic) }, onSubmit: useChange(channel, 'topic', 'The topic is set in Slack.', onDone) });
  return (
    <FormDialog title="Set the topic" submitLabel="Set" form={form} onClose={onClose}>
      <FormText name="topic" label="Topic" hint="Empty removes it" />
    </FormDialog>
  );
}

function Invite({ channel, onClose, onDone }: DialogProps) {
  const send = useChange(channel, 'invite', 'They are in the channel.', onDone);
  const form = useSchemaForm(slackInviteSchema, { defaultValues: { emails: '' }, onSubmit: ({ emails }) => send({ emails: emails.split(/[\s,;]+/) }) });
  return (
    <FormDialog title="Invite people" description="They must be in the Slack workspace already." submitLabel="Invite" form={form} onClose={onClose}>
      <FormText name="emails" label="Email addresses" required multiline minRows={2} hint="The ones they use in Slack, up to 20, with commas between them" />
    </FormDialog>
  );
}

/** What owners and admins do to a channel. One that was typed by hand has no id at Slack until the list is read. */
export function ChannelActions({ channel, onDone }: Readonly<{ channel: PortalRecord; onDone: Done }>) {
  const { org, session } = usePortal();
  const confirm = useConfirm();
  const [open, setOpen] = useState<'rename' | 'topic' | 'invite' | null>(null);
  const join = useChange(channel, 'join', 'The bot is in the channel.', onDone);
  const archive = useChange(channel, 'archive', 'Archived in Slack.', onDone);
  const { name, channelId, joined, archived } = channel.values;
  if (!canManage(session, org) || !str(channelId) || archived === true) return null;
  const now = (work: () => Promise<void>) => { work().catch((e: unknown) => notifyError(errorMessage(e))); };
  const askArchive = async () => {
    const yes = await confirm({
      title: `Archive #${str(name)}?`, message: 'Nobody can write in it any more. It can be opened again only in Slack.', confirmLabel: 'Archive', destructive: true,
    });
    if (yes) now(archive);
  };
  const props = { channel, onClose: () => setOpen(null), onDone: (r: PortalRecord | null) => { setOpen(null); onDone(r); } };
  return (
    <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>
      {joined !== true && <Button variant="outlined" onClick={() => now(join)}>Let the bot join</Button>}
      <Button onClick={() => setOpen('invite')}>Invite people</Button>
      <Button onClick={() => setOpen('topic')}>Set topic</Button>
      <Button onClick={() => setOpen('rename')}>Rename</Button>
      <Button color="error" onClick={() => void askArchive()}>Archive</Button>
      {open === 'rename' && <Rename {...props} />}
      {open === 'topic' && <Topic {...props} />}
      {open === 'invite' && <Invite {...props} />}
    </Stack>
  );
}

function EditMessage({ text, onSave, onClose }: Readonly<{ text: string; onSave: (text: string) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(slackMessageSchema, { defaultValues: { text }, onSubmit: (v) => onSave(v.text) });
  return (
    <FormDialog title="Change the message" description="Slack shows that it was edited." submitLabel="Save" form={form} onClose={onClose}>
      <FormText name="text" label="Message" required multiline minRows={3} />
    </FormDialog>
  );
}

/** Edit and Delete of a message the bot posted. */
export function MessageActions({ channel, ts, text, onDone }: Readonly<{ channel: string; ts: string; text: string; onDone: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [editing, setEditing] = useState(false);
  const save = async (now: string) => {
    await editLine(org.slug, channel, ts, now);
    setEditing(false);
    onDone();
  };
  const remove = async () => {
    if (!(await confirm({ title: 'Delete this message in Slack?', message: 'It disappears for everybody in the channel.', confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await deleteLine(org.slug, channel, ts);
      onDone();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <>
      <Button size="small" onClick={() => setEditing(true)}>Edit</Button>
      <Button size="small" color="error" onClick={() => void remove()}>Delete</Button>
      {editing && <EditMessage text={text} onSave={save} onClose={() => setEditing(false)} />}
    </>
  );
}

const day = (ts: string) => formatDateTime(new Date(Number(ts) * 1000).toISOString());

function Line({ channel, line, onThread, onDone }: Readonly<{ channel: string; line: SlackLine; onThread?: () => void; onDone: () => void }>) {
  if (line.event) return <Typography role="listitem" variant="caption" color="text.secondary">{line.text} · {day(line.ts)}</Typography>;
  return (
    <Paper variant="outlined" role="listitem" sx={{ p: 1.25 }}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{line.who}</Typography>
        {line.app && <Chip size="small" label="App" />}
        <Typography variant="caption" color="text.secondary" sx={{ flexGrow: 1 }}>{day(line.ts)}{line.edited && ' · edited'}</Typography>
        {line.mine && <MessageActions channel={channel} ts={line.ts} text={line.text} onDone={onDone} />}
      </Stack>
      <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{line.text}</Typography>
      {line.files.length > 0 && <Typography variant="caption" color="text.secondary">Files: {line.files.join(', ')}</Typography>}
      {onThread && <Button size="small" onClick={onThread}>{line.replies === 0 ? 'Reply' : `${count(line.replies)} ${line.replies === 1 ? 'reply' : 'replies'}`}</Button>}
    </Paper>
  );
}

/** What was said, oldest first, or one thread. Slack is asked every time; nothing of it is kept here. */
function Lines({ channel, thread, onThread }: Readonly<{ channel: string; thread: string; onThread: (ts: string) => void }>) {
  const { org } = usePortal();
  const first = useApi<SlackHistory>(historyPath(org.slug, channel, thread));
  const [later, setLater] = useState<SlackHistory[]>([]);
  const [busy, setBusy] = useState(false);
  if (first.error) return <Problem error={first.error} retry={first.reload} />;
  if (!first.data) return <Loading />;
  const pages = [first.data, ...later];
  const { next } = pages.at(-1)!;
  const all = pages.flatMap((p) => p.items);
  // Slack gives a channel newest first, a thread from its start.
  const rows = thread ? all : [...all].reverse();
  const more = async () => {
    setBusy(true);
    try {
      const page = await request<SlackHistory>(historyPath(org.slug, channel, thread, next));
      setLater((o) => [...o, page]);
    } catch (e) {
      notifyError(errorMessage(e));
    }
    setBusy(false);
  };
  const again = () => { setLater([]); first.reload(); };
  const label = thread ? 'More replies' : 'Older messages';
  const button = next && <Button onClick={() => void more()} disabled={busy} sx={{ alignSelf: 'center' }}>{busy ? 'Reading…' : label}</Button>;
  return (
    <Stack spacing={1}>
      {!thread && button}
      {rows.length === 0 && <Empty>Nothing was said in this channel yet.</Empty>}
      <Stack spacing={1} role="list" aria-label={thread ? 'Thread' : 'Messages in Slack'}>
        {rows.map((l) => <Line key={l.ts} channel={channel} line={l} onDone={again} onThread={thread ? undefined : () => onThread(l.ts)} />)}
      </Stack>
      {thread && button}
      <Button onClick={again} sx={{ alignSelf: 'flex-start' }}>Read again</Button>
    </Stack>
  );
}

/** The channel as Slack has it, or the thread that is open in it. */
export function SlackTalk({ channel, thread, setThread }: Readonly<{ channel: string; thread: string; setThread: (ts: string) => void }>) {
  return (
    <Box>
      {thread && <Button onClick={() => setThread('')} sx={{ mb: 1 }}>Back to the channel</Button>}
      <Lines key={thread} channel={channel} thread={thread} onThread={setThread} />
    </Box>
  );
}
