/**
 * Build and release messages: the Slack channel that hears when a build fails, a release goes live in a store or a
 * version is deployed. The channel is picked from the organization's own Slack workspace, which Integrations reads; no
 * key is kept here. Every message sent is listed with how it went.
 */
import { Card, Form, FormSelect, FormSubmit, FormSwitch, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import {
  buildsPath, saveSettings, slackChannelsPath, testBuildMessage,
  type BuildsOverview, type BuildSettings, type SlackChannel,
} from './api.ts';
import { message, Rows, Status, useAct } from './common.tsx';
import { buildSettingsSchema } from './schemas.ts';

/** What can be told, as the server has it. */
export const BUILD_EVENTS = [
  { value: 'build-built', label: 'A build of an app is ready' },
  { value: 'build-failed', label: 'A build of an app failed' },
  { value: 'store-sent', label: 'A release is sent to a store' },
  { value: 'store-rollout', label: 'A release rolls out to more people' },
  { value: 'store-live', label: 'A release is live in a store' },
  { value: 'store-stopped', label: 'A release is rejected, halted or cancelled' },
  { value: 'deployed', label: 'A version is deployed' },
  { value: 'rolled-back', label: 'A version is rolled back' },
];

const channelLabel = (c: SlackChannel) => `#${c.name}${c.private ? ' (private)' : ''}${c.member ? '' : ' (add the app to it first)'}`;

type Props = Readonly<{ initial: BuildSettings; disabled: boolean; onSaved: () => void }>;

export function BuildForm({ initial, disabled, onSaved }: Props) {
  const { org } = usePortal();
  // Only owners and admins may read the workspace and the messages sent.
  const channels = useApi<{ team: string; channels: SlackChannel[] }>(disabled ? null : slackChannelsPath(org.slug));
  const sent = useApi<BuildsOverview>(disabled ? null : buildsPath(org.slug));
  const { busy, act } = useAct();
  const form = useSchemaForm(buildSettingsSchema, {
    defaultValues: { enabled: initial.enabled, channelId: initial.channelId, problemChannelId: initial.problemChannelId, events: initial.events },
    onSubmit: async (checked) => {
      await saveSettings(org.slug, 'builds', checked as BuildSettings);
      notifySuccess('Settings saved.');
      onSaved();
      sent.reload();
    },
  });
  const known = (channels.data?.channels ?? []).map((c) => ({ value: c.id, label: channelLabel(c) }));
  // A channel saved earlier stays in the list even while the workspace cannot be read.
  const pick = (id: string, name: string) => (id && !known.some((k) => k.value === id) ? [{ value: id, label: `#${name || id}` }] : []);
  const main = [...pick(initial.channelId, initial.channelName), ...known];
  const problems = [{ value: '', label: 'The same channel' }, ...pick(initial.problemChannelId, initial.problemChannelName), ...known];
  return (
    <Stack spacing={2}>
      <Card title="Build and release messages">
        <Form form={form} spacing={1.5} sx={{ maxWidth: 560 }}>
          <FormSwitch name="enabled" label="Tell a Slack channel about builds, releases and deploys" disabled={disabled} />
          {channels.error && (
            <Alert severity="warning" action={<Button color="inherit" onClick={channels.reload}>Try again</Button>}>
              {message(channels.error)}
            </Alert>
          )}
          <FormSelect name="channelId" label="Channel" options={main} hint="Picked from your Slack workspace. Connect Slack in Integrations first." disabled={disabled} />
          <FormSelect name="problemChannelId" label="Channel for what went wrong" options={problems} hint="Failed builds, rejected releases and rollbacks can go to a channel of their own." disabled={disabled} />
          <FormSelect name="events" label="What to tell" options={BUILD_EVENTS} slotProps={{ select: { multiple: true } }} disabled={disabled} />
          <Stack direction="row" spacing={1}>
            <Box><FormSubmit disabled={disabled} /></Box>
            <Button variant="outlined" color="inherit" disabled={disabled || busy || !initial.channelId} onClick={() => void act(() => testBuildMessage(org.slug).then(() => sent.reload()), 'A test message is on its way.')}>
              Send a test message
            </Button>
          </Stack>
        </Form>
      </Card>
      {!disabled && sent.data && (
        <Card title="Messages sent">
          <Rows
            label="Messages sent" head={['When', 'What', 'Channel', 'How it went']} empty="Nothing was sent yet."
            rows={sent.data.posts.map((p) => ({ key: p.id, cells: [p.at, p.title, `#${p.channel}`, <Result key="r" status={p.status} error={p.error} />] }))}
          />
        </Card>
      )}
    </Stack>
  );
}

function Result({ status, error }: Readonly<{ status: string; error: string | null }>) {
  return <Stack spacing={0.5}><Status value={status} />{error && <Box component="span" sx={{ typography: 'caption', color: 'text.secondary' }}>{error}</Box>}</Stack>;
}
