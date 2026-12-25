/** Fills the staging database with production's data, with everything about people masked before it leaves production. */
import { Card, FormCheckboxes, FormText, FormSubmit, Form, KeyValues, notifySuccess, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { byteText, Empty, Loaded } from './common.tsx';
import { ask, toolPath, type Ready } from './serverTools.ts';
import { JobCard, Reason, reason, ToolPage, useBackups } from './ServerTools.tsx';

const ABOUT = 'Copies databases from production to staging, so that staging can be tried with data of the right shape and size. It only ever goes in this direction.';

export function DataClone({ title }: Readonly<{ title: string }>) {
  return <ToolPage title={title} description={ABOUT}>{(now) => <Page now={now} />}</ToolPage>;
}

function Page({ now }: Readonly<{ now: Ready }>) {
  const { org } = usePortal();
  const { data, reload } = useBackups();
  const job = data?.job ?? null;
  return (
    <>
      {job && <JobCard job={job} />}
      <Card title="What is copied">
        <Stack spacing={1}>
          <Typography variant="body2">Names, emails, phone numbers, addresses, messages, free text and every other text the platform does not know are replaced inside production, before a byte leaves it. Ids, dates, amounts, states and the like stay, so that pages work.</Typography>
          <Typography variant="body2">Passwords, keys, sign-ins, files and queues are left out. The databases you pick are replaced on staging, whole.</Typography>
        </Stack>
      </Card>
      {now.staging.ready ? (
        <Loaded<{ databases: Array<{ name: string; bytes: number }> }> path={toolPath(org.slug, `databases/${now.databases[0]}`)}>
          {({ databases }) => (databases.length === 0 ? <Empty>Production has no database to copy.</Empty> : <CopyForm key={job ? 'busy' : 'free'} now={now} databases={databases} busy={Boolean(job)} onStarted={reload} />)}
        </Loaded>
      ) : (
        <Alert severity="info">
          {now.staging.why} To use this page, run a second MongoDB for staging, give its container the label dashapp.role=staging-database, and name it as STAGING_DATABASE in platform/server-tools.env on the server.
        </Alert>
      )}
    </>
  );
}

const copySchema = (phrase: string) => y.object({
  databases: y.array(y.string().defined()).min(1, 'Choose at least one database.').default([]),
  confirm: y.string().trim().default('').oneOf([phrase], `Type "${phrase}" to confirm.`),
  reason,
});

function CopyForm({ now, databases, busy, onStarted }: Readonly<{ now: Ready; databases: Array<{ name: string; bytes: number }>; busy: boolean; onStarted: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(copySchema(now.stagingPhrase), {
    defaultValues: { databases: [], confirm: '', reason: '' },
    onSubmit: async (typed) => {
      await ask(org.slug, 'clone', typed);
      notifySuccess('The copy has started.');
      onStarted();
    },
  });
  const off = busy || now.locked;
  return (
    <Card title="Copy to staging">
      <Form form={form}>
        <Stack spacing={2}>
          <KeyValues items={[['From', now.databases[0]!], ['To', now.stagingName]]} />
          <FormCheckboxes name="databases" label="Databases" options={databases.map((d) => ({ value: d.name, label: `${d.name} (${byteText(d.bytes)})` }))} disabled={off} />
          <FormText name="confirm" label={`Type "${now.stagingPhrase}" to confirm`} autoComplete="off" disabled={off} />
          <Reason />
          <div><FormSubmit disabled={off}>Replace staging</FormSubmit></div>
        </Stack>
      </Form>
    </Card>
  );
}
