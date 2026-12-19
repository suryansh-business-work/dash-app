import {
  Card, Form, formatDateTime, FormNumber, FormSubmit, FormSwitch, FormText, Loading, notifySuccess, Problem, request, rules, SectionHeader, useApi, useConfirm, usePortal,
  useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { at, type Settings as Values } from './api.ts';
import { useAct } from './common.tsx';

type Answer = { settings: Values; mayEdit: boolean };

/** Stops every workflow where it is, or lets them go on. */
export function PauseAll({ org, paused, by, since, may, onChanged }: Readonly<{
  org: string; paused: boolean; by: string; since: string | null; may: boolean; onChanged: () => void;
}>) {
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const go = async () => {
    const ask = { title: 'Pause every workflow?', message: 'Runs stop where they are and nothing new starts, until someone resumes them.', confirmLabel: 'Pause everything', destructive: true };
    if (!paused && !(await confirm(ask))) return;
    await act(() => request(at(org, `flow-settings/${paused ? 'resume-all' : 'pause-all'}`), { method: 'POST' }), paused ? 'Workflows go on' : 'Everything is paused');
    onChanged();
  };
  const button = may && <Button size="small" color={paused ? 'inherit' : 'error'} variant="outlined" disabled={busy} onClick={() => void go()}>{paused ? 'Resume everything' : 'Pause everything'}</Button>;
  if (paused) return <Alert severity="warning" action={button}>{`Every workflow is paused${since ? ` since ${formatDateTime(since)}` : ''} by ${by}.`}</Alert>;
  return button || null;
}

const NUMBERS = [
  ['maxParallelRuns', 1, 50, 'Runs at the same time', 'More wait in line.'],
  ['maxRunsPerDay', 1, 100_000, 'Runs in 24 hours', 'Of all workflows together. Tests do not count.'],
  ['maxStepsPerRun', 5, 2000, 'Steps in one run', 'Ends a run that goes round and round.'],
  ['maxTokensPerRun', 1000, 5_000_000, 'AI tokens in one run', 'Keeps the cost of one run in hand.'],
  ['approvalHours', 1, 720, 'Time to answer a question (hours)', 'Unless the step says otherwise.'],
  ['retentionDays', 1, 730, 'Keep runs for (days)', 'Older runs are removed with what they held.'],
] as const;
const LISTS = [
  ['askFirst', 'Ask before changing', 'Portals, one per line, such as finance. A run stops and asks an owner or admin before it changes a record there.'],
  ['blocked', 'Never change', 'Portals or portal.module, one per line, such as hr or finance.payments.'],
  ['allowedHosts', 'Web addresses a run may call', 'One per line, such as api.example.com. Empty: any public address.'],
] as const;

const lines = y.array(y.string().defined()).defined().transform((_, typed: string) => typed.split('\n'));
const RULES = y.object({
  ...Object.fromEntries(NUMBERS.map(([key, low, high]) => [key, rules.whole(low, high)])),
  ...Object.fromEntries(LISTS.map(([key]) => [key, lines])),
  aiModel: rules.text(100), notifyApprovals: y.boolean(), notifyFailures: y.boolean(), version: y.number(),
});

function RulesForm({ org, answer, onSaved }: Readonly<{ org: string; answer: Answer; onSaved: () => void }>) {
  const { settings } = answer;
  const form = useSchemaForm(RULES, {
    defaultValues: { ...settings, ...Object.fromEntries(LISTS.map(([key]) => [key, settings[key].join('\n')])) },
    onSubmit: async (body) => {
      await request(at(org, 'flow-settings'), { method: 'PUT', body });
      notifySuccess('Saved');
      onSaved();
    },
  });
  const off = !answer.mayEdit;
  return (
    <Form form={form} label="Rules for workflows">
      <Card title="Limits">
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))', gap: 1.5 }}>
          {NUMBERS.map(([key, , , label, help]) => <FormNumber key={key} name={key} label={label} disabled={off} hint={help} />)}
        </Box>
      </Card>
      <Card title="Safety">
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(280px, 1fr))', gap: 1.5 }}>
          {LISTS.map(([key, label, help]) => <FormText key={key} name={key} label={label} multiline minRows={3} disabled={off} hint={help} />)}
        </Box>
      </Card>
      <Card title="AI">
        <FormText name="aiModel" label="AI model" disabled={off} hint="For every AI step that names none. Empty: the one AI settings choose." sx={{ maxWidth: 360 }} />
      </Card>
      <Card title="Emails">
        <Stack>
          <FormSwitch name="notifyApprovals" label="Tell people when a run asks them something" disabled={off} />
          <FormSwitch name="notifyFailures" label="Tell the owner when a run that started on its own fails" disabled={off} />
        </Stack>
      </Card>
      {!off && <FormSubmit disabled={!form.changed} sx={{ alignSelf: 'flex-start' }} />}
    </Form>
  );
}

/** The organization's rules for every workflow. */
export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Answer>(at(org.slug, 'flow-settings'));
  const s = data?.settings;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Limits, safety and emails for every workflow of the organization." />
      {error ? <Problem error={error} retry={reload} /> : !data || !s ? <Loading /> : (
        <>
          <Box><PauseAll org={org.slug} paused={s.paused} by={s.pausedBy} since={s.pausedAt} may={data.mayEdit} onChanged={reload} /></Box>
          <RulesForm key={s.version} org={org.slug} answer={data} onSaved={reload} />
        </>
      )}
    </Stack>
  );
}
