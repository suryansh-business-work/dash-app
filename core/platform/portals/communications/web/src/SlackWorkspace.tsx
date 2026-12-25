/**
 * Slack workspace: the channels on the left, the selected channel on the right with what was posted from here, what
 * was said in Slack, and a composer. A message is queued here and posted by the organization's Slack connection in
 * Integrations, which writes back whether Slack took it and the link to it.
 */
import {
  canManage, Form, formatDateTime, FormDialog, FormSubmit, FormSwitch, FormText, notifySuccess, type PortalRecord, type RecordPage, SectionHeader, Stat, StatusChip, useApi, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { createRecord, listPath, slackSummaryPath, str, type SlackSummary } from './api.ts';
import { count, Empty, Loading, Problem, statusTone } from './common.tsx';
import { slackMessagesPath, type LogPage } from './deskApi.ts';
import { slackChannelSchema, slackPostSchema } from './schemas.ts';
import { SlackAccess } from './SlackAccess.tsx';
import { ChannelActions, MessageActions, NewChannel, SlackTalk } from './SlackChannel.tsx';

/** Where a channel's messages go: its Slack ID when known (survives a rename), else #name. */
export const channelTarget = (c: PortalRecord) => str(c.values.channelId) || `#${str(c.values.name)}`;

/** A log title for a message: its first line, shortened. */
export function titleOf(text: string): string {
  const line = text.trim().replace(/\n[\s\S]*/, '');
  return line.length > 60 ? `${line.slice(0, 59)}…` : line;
}

function AddChannel({ org, onClose, onAdded }: Readonly<{ org: string; onClose: () => void; onAdded: (r: PortalRecord) => void }>) {
  const form = useSchemaForm(slackChannelSchema, {
    defaultValues: { name: '', channelId: '', purpose: '', private: false },
    onSubmit: async (values) => onAdded(await createRecord(org, 'slack-channels', { ...values, active: true })),
  });
  return (
    <FormDialog title="Add a channel" description="Invite the bot to the channel in Slack first (/invite), or it cannot post there." submitLabel="Add" form={form} onClose={onClose}>
      <FormText name="name" label="Channel name" required hint="Without the #, e.g. support-alerts" />
      <FormText name="channelId" label="Channel ID" hint="Optional: Slack → channel details → C0123…" />
      <FormText name="purpose" label="Purpose" />
      <FormSwitch name="private" label="Private channel" />
    </FormDialog>
  );
}

/** What was posted from here, with how it went and, for one's own, Edit and Delete. */
function Posted({ channel, log }: Readonly<{ channel: PortalRecord; log: ReturnType<typeof useApi<LogPage>> }>) {
  const { org, session } = usePortal();
  const mine = (m: PortalRecord) => m.values.status === 'sent' && (canManage(session, org) || m.createdBy === session.user.email);
  const messages = [...(log.data?.items ?? [])].reverse();
  return (
    <>
      {log.error && <Problem error={log.error} retry={log.reload} />}
      {log.loading && !log.data && <Loading />}
      {log.data && messages.length === 0 && <Empty>Nothing posted to this channel yet.</Empty>}
      <Stack spacing={1} role="list" aria-label="Messages">
        {messages.map(({ values: v, ...m }) => {
          // Integrations keeps the channel and the moment by which Slack knows the message.
          const [at, ts] = str(v.reference).split('/');
          return (
            <Paper key={m.id} variant="outlined" sx={{ p: 1.25 }} role="listitem">
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', mb: 0.5, flexWrap: 'wrap' }}>
                <StatusChip label={v.status === 'deleted' ? 'Deleted in Slack' : str(v.status)} tone={statusTone('status', str(v.status))} />
                <Typography variant="caption" color="text.secondary" sx={{ flexGrow: 1 }}>{formatDateTime(str(v.sentAt) || m.createdAt)}{str(v.editedAt) && ' · edited'}</Typography>
                {str(v.permalink) && <Link href={str(v.permalink)} target="_blank" rel="noopener noreferrer" variant="caption">Open in Slack</Link>}
                {ts && at === channel.values.channelId && mine({ values: v, ...m }) && <MessageActions channel={channel.id} ts={ts} text={str(v.text)} onDone={log.reload} />}
              </Stack>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(v.text)}</Typography>
              {str(v.error) && <Typography variant="caption" color="error">{str(v.error)}</Typography>}
            </Paper>
          );
        })}
      </Stack>
    </>
  );
}

function Conversation({ channel, onChanged }: Readonly<{ channel: PortalRecord; onChanged: (r: PortalRecord | null) => void }>) {
  const { org: here, session } = usePortal();
  const org = here.slug;
  const target = channelTarget(channel);
  const log = useApi<LogPage>(slackMessagesPath(org, target));
  const [view, setView] = useState<'posted' | 'slack'>('posted');
  const { purpose, topic, channelId, people, archived } = channel.values;
  // What is said in a private channel is for its people; here only owners and admins may look.
  const readable = Boolean(str(channelId)) && archived !== true && (channel.values.private !== true || canManage(session, here));
  const [thread, setThread] = useState('');
  const [more, setMore] = useState(false);
  const inSlack = readable && view === 'slack';
  const answers = inSlack ? thread : '';
  const form = useSchemaForm(slackPostSchema, {
    defaultValues: { text: '', senderName: '', senderIcon: '', layout: '' },
    onSubmit: async ({ text, ...look }) => {
      const set = Object.fromEntries(Object.entries({ ...look, thread: answers }).filter(([, v]) => v));
      await createRecord(org, 'slack-messages', { title: titleOf(text), channel: target, text, ...set, origin: 'manual', status: 'queued' });
      form.reset({ ...look, text: '', layout: '' });
      log.reload();
      if (answers) notifySuccess('Your answer is on its way. Press Read again to see it.');
    },
  });
  return (
    <Stack spacing={1.5} sx={{ minWidth: 0 }}>
      <Box>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="h2" component="h2" sx={{ overflowWrap: 'anywhere' }}>#{str(channel.values.name)}</Typography>
          {typeof people === 'number' && <Chip size="small" label={`${count(people)} ${people === 1 ? 'person' : 'people'}`} />}
        </Stack>
        {str(purpose) && <Typography variant="body2" color="text.secondary">{str(purpose)}</Typography>}
        {str(topic) && <Typography variant="body2" color="text.secondary">Topic: {str(topic)}</Typography>}
      </Box>
      <ChannelActions channel={channel} onDone={onChanged} />
      {archived === true && <Alert severity="warning">This channel is archived in Slack: nothing can be posted to it.</Alert>}
      {channel.values.active === false && <Alert severity="warning">This channel is switched off: alerts do not go to it.</Alert>}
      {readable && (
        <ToggleButtonGroup exclusive value={view} onChange={(_, v: 'posted' | 'slack' | null) => v && setView(v)} aria-label="Which messages">
          <ToggleButton value="posted">Posted from here</ToggleButton>
          <ToggleButton value="slack">Said in Slack</ToggleButton>
        </ToggleButtonGroup>
      )}
      {inSlack ? <SlackTalk channel={channel.id} thread={thread} setThread={setThread} /> : <Posted channel={channel} log={log} />}
      {archived !== true && (
        <Form form={form} spacing={1}>
          <FormText name="text" label={answers ? 'Answer in the thread' : `Message #${str(channel.values.name)}`} multiline minRows={2} />
          {more && (
            <>
              <FormText name="senderName" label="Posted as" hint="A name in place of the app's. The Slack app needs the permission chat:write.customize." />
              <FormText name="senderIcon" label="Picture" hint="An emoji such as :bell:, or the https address of a picture" />
              <FormText name="layout" label="Layout" multiline minRows={3} maxRows={12} hint={<>Copy it from Slack&apos;s <Link href="https://app.slack.com/block-kit-builder" target="_blank" rel="noopener noreferrer">Block Kit Builder</Link>. The message above is then what notifications show.</>} />
            </>
          )}
          <Stack direction="row" sx={{ gap: 1 }}>
            <FormSubmit color="primary" busyLabel="Queuing…">Post</FormSubmit>
            {!more && <Button onClick={() => setMore(true)}>Name, picture and layout</Button>}
          </Stack>
        </Form>
      )}
    </Stack>
  );
}

export function SlackWorkspace({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const channels = useApi<RecordPage>(listPath(org.slug, 'slack-channels', {}, 'name'));
  const summary = useApi<SlackSummary>(slackSummaryPath(org.slug));
  const [added, setAdded] = useState<PortalRecord[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [adding, setAdding] = useState<'create' | 'list' | null>(null);
  const all = [...(channels.data?.items ?? []), ...added.filter((a) => !channels.data?.items.some((c) => c.id === a.id))];
  const close = () => setAdding(null);
  const changed = (r: PortalRecord | null) => {
    if (r) {
      setAdded((a) => [...a.filter((x) => x.id !== r.id), r]);
      setChosen(r.id);
    }
    close();
    channels.reload();
  };
  const selected = all.find((c) => c.id === chosen) ?? all[0] ?? null;
  const s = summary.data;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Post to the organization's Slack channels. Messages go out through the Slack connection in Integrations."
        actions={(
          <>
            <Button onClick={() => setAdding('list')}>Add channel</Button>
            {canManage(session, org) && <Button variant="contained" onClick={() => setAdding('create')}>Create in Slack</Button>}
          </>
        )}
      />
      <SlackAccess onSynced={channels.reload} />
      {s && (
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' }, gap: 1.5 }}>
          <Stat label="Messages" value={count(s.total)} />
          <Stat label="Posted" value={count(s.sent)} />
          <Stat label="Waiting" value={count(s.waiting)} hint="Queued for Integrations" />
          <Stat label="Failed" value={count(s.failed)} hint={s.failed ? 'Usually the bot is not in the channel' : undefined} />
        </Box>
      )}
      {channels.error && <Problem error={channels.error} retry={channels.reload} />}
      {channels.loading && !channels.data && <Loading />}
      {channels.data && all.length === 0 && <Alert severity="info">No channels yet. Refresh from Slack, or add the channels the bot has been invited to.</Alert>}
      {selected && (
        <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '260px 1fr' }, gap: 2, alignItems: 'start' }}>
          <Paper variant="outlined">
            <List dense aria-label="Channels">
              {all.map((c) => (
                <ListItem key={c.id} disablePadding>
                  <ListItemButton selected={c.id === selected.id} onClick={() => setChosen(c.id)}>
                    <ListItemText primary={`#${str(c.values.name)}`} secondary={[c.values.archived ? 'Archived' : '', c.values.private ? 'Private' : '', str(c.values.purpose)].filter(Boolean).join(' · ') || undefined} />
                  </ListItemButton>
                </ListItem>
              ))}
            </List>
          </Paper>
          <Conversation key={selected.id} channel={selected} onChanged={changed} />
        </Box>
      )}
      {adding === 'list' && <AddChannel org={org.slug} onClose={close} onAdded={changed} />}
      {adding === 'create' && <NewChannel onClose={close} onDone={changed} />}
    </Stack>
  );
}
