/** How end to end runs are started and what surrounds them: the CI workflow, the schedule, the safety mode and the Slack alert. */
import { Card, errorMessage, Form, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, notifyError, orgApi, request, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { E2eSettingsData, SlackChannel, SlackChannels } from './api.ts';
import { grid, projectOptions, useProjects } from './common.tsx';
import { SavedPage } from './Platform.tsx';
import { e2eSettingsSchema, suiteList } from './schemas.ts';

const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'].map((label, value) => ({ value: String(value), label }));
const EVERY = [{ value: 'daily', label: 'Every day' }, { value: 'weekly', label: 'Every week' }];

function Channels({ saved, channels, onLoaded }: Readonly<{ saved: E2eSettingsData; channels: SlackChannel[]; onLoaded: (channels: SlackChannel[]) => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const load = async () => {
    setBusy(true);
    try {
      onLoaded((await request<SlackChannels>(`${orgApi(org.slug)}/e2e/channels`)).channels);
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const options = channels.map((c) => ({ value: c.id, label: `#${c.name}` }));
  if (saved.slackChannel && !channels.some((c) => c.id === saved.slackChannel)) options.unshift({ value: saved.slackChannel, label: `#${saved.slackChannelName || saved.slackChannel}` });
  return (
    <Stack direction="row" spacing={1.5} sx={{ alignItems: 'flex-start' }}>
      <Box sx={{ flexGrow: 1 }}><FormSelect name="slackChannel" label="Channel" none="Not chosen" options={options} /></Box>
      <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void load()} sx={{ mt: 1 }}>Load channels</Button>
    </Stack>
  );
}

function E2eForm({ saved, save, banner, footer }: Readonly<{
  saved: { settings: E2eSettingsData }; save: (settings: E2eSettingsData) => Promise<void>; banner: ReactNode; footer: ReactNode;
}>) {
  const projects = useProjects();
  const [channels, setChannels] = useState<SlackChannel[]>([]);
  const form = useSchemaForm(e2eSettingsSchema, {
    defaultValues: { ...saved.settings, suites: saved.settings.suites.join(', ') },
    onSubmit: async ({ suites, ...settings }) => save({
      ...settings, suites: suiteList(suites), slackChannelName: channels.find((c) => c.id === settings.slackChannel)?.name ?? (settings.slackChannel ? saved.settings.slackChannelName : ''),
    }),
  });
  return (
    <Form form={form} label="End to end settings" spacing={1.5}>
      {banner}
      <Card title="The tests in your CI">
        <Box sx={grid}>
          <FormSelect name="project" label="Project" none="Not chosen" options={projectOptions(projects.data?.items ?? [])} hint="The project whose CI token sends the results." />
          <FormText name="repo" label="Repository" placeholder="owner/name" hint="The repository on GitHub." />
          <FormText name="workflow" label="Workflow file" placeholder="e2e.yml" hint="It must take the inputs dispatch_id, suites and safety_mode." />
          <FormText name="ref" label="Branch or tag" hint="What the workflow runs on, such as staging." />
          <FormText name="suites" label="Suites" hint="Separated by commas. Empty runs every suite." />
        </Box>
      </Card>
      <Card title="Schedule">
        <FormSwitch name="schedule" label="Start a run by itself" />
        <Box sx={{ ...grid, mt: 1 }}>
          <FormSelect name="frequency" label="How often" options={EVERY} />
          <FormText name="timeOfDay" label="Time (UTC)" placeholder="02:00" />
          <FormSelect name="weekday" label="Day of a weekly run" options={DAYS} />
        </Box>
      </Card>
      <Card title="Safety mode">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>While a run is on, messages of this organization are held, so the tests cannot reach real people.</Typography>
        <FormSwitch name="muteMessages" label="Hold outgoing messages" />
        <FormSwitch name="holdOtp" label="Hold one-time codes" />
        <FormSwitch name="purgeAfter" label="Clear the held messages of the test accounts when the run ends" />
        <Box sx={{ ...grid, mt: 1 }}>
          <FormText name="testDomain" label="Test accounts' email domain" placeholder="test.example.com" />
          <FormText name="testPhone" label="Test accounts' phone number" placeholder="+15550100" />
          <FormNumber name="safetyMinutes" label="Longest a run may take (minutes)" hint="The mode ends then, and a run without results is timed out." />
        </Box>
      </Card>
      <Card title="Failure alert">
        <FormSwitch name="alert" label="Tell a Slack channel when a run fails or gives no results" />
        <Channels saved={saved.settings} channels={channels} onLoaded={setChannels} />
      </Card>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}><FormSubmit />{footer}</Stack>
    </Form>
  );
}

export function E2eSettings({ title }: Readonly<{ title: string }>) {
  return (
    <SavedPage<E2eSettingsData> title={title} description="Where end to end runs start, when they start by themselves, and what is held while they run." path="e2e/settings">
      {(parts) => <E2eForm {...parts} />}
    </SavedPage>
  );
}
