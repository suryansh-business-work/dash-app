/** Push notifications and pop-ups: the list, how many people one would reach, and a test to a few of them first. */
import { Card, Form, FormField, FormSelect, FormSubmit, FormText, listQuery, moduleApi, ModuleSection, SectionHeader, Stat, useApi, usePortal, useSchemaForm, withQuery } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { str, type Page } from './api.ts';
import { choices, RecordSelect, useModule } from './common.tsx';
import { addresses } from './campaigns/api.ts';
import { PopupCard } from './Popups.tsx';
import { pushTestSchema, reachSchema } from './schemas.ts';
import { estimateReach, testNotification, type Reach, type TestAnswer } from './engagementApi.ts';

const PLATFORMS: Array<[string, string]> = [['all', 'Every device'], ['ios', 'iPhones and iPads'], ['android', 'Android phones'], ['web', 'Browsers']];
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } } as const;

export function Notifications({ title }: Readonly<{ title: string }>) {
  const module = useModule('notifications');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Push notifications, in-app messages and pop-ups for the people who use your app or site." />
      <Box sx={two}>
        <ReachCard />
        <TestCard />
      </Box>
      <PopupCard />
      <ModuleSection module={module} title="All notifications" />
    </Stack>
  );
}

function ReachCard() {
  const { org } = usePortal();
  const [reach, setReach] = useState<Reach | null>(null);
  const form = useSchemaForm(reachSchema, { defaultValues: { audience: '', platform: 'all' }, onSubmit: async ({ audience, platform }) => setReach(await estimateReach(org.slug, audience, platform)) });
  return (
    <Card title="How many would get it">
      <Form form={form}>
        <FormField<string> name="audience">{({ value, onChange }) => <RecordSelect module="audiences" label="Audience" none="Everyone" value={value} onChange={(id) => { onChange(id); setReach(null); }} />}</FormField>
        <FormSelect name="platform" label="Device" options={choices(PLATFORMS)} onChange={() => setReach(null)} />
        <div><FormSubmit variant="outlined" busyLabel="Counting…">Count them</FormSubmit></div>
        {reach && (
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))' }} role="status">
            <Stat label="People" value={reach.people} hint={`${reach.leftOut} left out by their own choice`} />
            <Stat label="With a device" value={reach.withDevice} hint={reach.devices.map((d) => `${d.count} ${d.platform}`).join(', ')} />
          </Box>
        )}
      </Form>
    </Card>
  );
}

function TestCard() {
  const { org } = usePortal();
  const pushes = useApi<Page>(withQuery(moduleApi(org.slug, 'notifications'), listQuery({ filters: { kind: 'push' }, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const items = pushes.data?.items ?? [];
  const [answer, setAnswer] = useState<TestAnswer | null>(null);
  const form = useSchemaForm(pushTestSchema, { defaultValues: { notification: '', to: '' }, onSubmit: async ({ notification, to }) => setAnswer(await testNotification(org.slug, notification, addresses(to))) });
  const names = (who: string[]) => who.join(', ');
  return (
    <Card title="Test it first">
      <Form form={form}>
        <FormSelect name="notification" label="Push notification" options={items.map((n) => ({ value: n.id, label: str(n.values.title) }))} hint={pushes.error?.message ?? (items.length === 0 ? 'Make a push notification below first.' : undefined)} />
        <FormText name="to" label="Send it to" multiline hint="Email addresses, at most 10. Empty sends it to you." />
        <div><FormSubmit variant="outlined" busyLabel="Sending…">Send a test</FormSubmit></div>
        {answer && answer.sent.length > 0 && <Alert severity="success">Sent to {names(answer.sent)}.</Alert>}
        {answer && answer.withoutDevice.length > 0 && <Alert severity="warning">No device yet, so it shows only in their inbox: {names(answer.withoutDevice)}.</Alert>}
        {answer && answer.leftOut.length > 0 && <Alert severity="info">Left out, they turned notifications off: {names(answer.leftOut)}.</Alert>}
      </Form>
    </Card>
  );
}
