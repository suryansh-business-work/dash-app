/** How release confidence is worked out, what raises bugs by itself, the limits of the board, and how long runs are kept. */
import {
  canManage, Card, errorMessage, Form, formatDateTime, FormNumber, FormSubmit, FormSwitch, Loading, notifySuccess, orgApi, Problem, request, SectionHeader, useApi, useChoices,
  usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { SavedSettings, SignalId } from './api.ts';
import { grid, isConflict } from './common.tsx';
import { SIGNALS } from './Quality.tsx';
import { settingsSchema } from './schemas.ts';

const HELP: Record<SignalId, string> = {
  automated: 'The pass rate of the newest run of each kind on the main branch.',
  coverage: 'The lines covered, as your CI last reported.',
  manual: 'The pass rate of the newest manual run.',
  bugs: 'Starts at 100 and drops for every open bug, the most for critical ones.',
  stability: 'Drops for every flaky test.',
  regression: 'Drops for every test that passed before and fails now.',
};

function SettingsForm({ saved, reload }: Readonly<{ saved: SavedSettings; reload: () => void }>) {
  const { org, session } = usePortal();
  const locked = !canManage(session, org);
  const stages = useChoices('cases', 'stage').offered();
  const [conflict, setConflict] = useState('');
  const form = useSchemaForm(settingsSchema(stages.map((s) => s.value)), {
    defaultValues: { ...saved.settings, columnLimits: Object.fromEntries(stages.map((s) => [s.value, saved.settings.columnLimits[s.value] ?? 0])) },
    onSubmit: async ({ columnLimits, ...settings }) => {
      const limits = Object.fromEntries(Object.entries(columnLimits).filter(([, n]) => n > 0));
      try {
        await request(`${orgApi(org.slug)}/tests-settings`, { method: 'PUT', body: { settings: { ...settings, columnLimits: limits }, version: saved.version } });
      } catch (error) {
        if (!isConflict(error)) throw error;
        setConflict(errorMessage(error));
        return;
      }
      notifySuccess('Settings saved.');
      reload();
    },
  });
  const number = (name: string, label: string, hint: string) => <FormNumber key={name} name={name} label={label} hint={hint} disabled={locked} slotProps={{ htmlInput: { min: 0 } }} />;

  return (
    <Form form={form} label="Settings" spacing={1.5}>
      {locked && <Alert severity="info">Only an owner or an admin can change these.</Alert>}
      {conflict && <Alert severity="warning" action={<Button color="inherit" onClick={reload}>Reload</Button>}>{conflict}</Alert>}
      <Card title="What counts">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>
          How much each signal weighs in the score. 0 leaves it out, and a signal with nothing to go by is not counted.
        </Typography>
        <Box sx={grid}>
          {(Object.keys(SIGNALS) as SignalId[]).map((id) => number(`weights.${id}`, SIGNALS[id], HELP[id]))}
        </Box>
      </Card>
      <Card title="When a release is ready">
        <Box sx={grid}>
          {number('high', 'High from', 'A score from here is high confidence.')}
          {number('medium', 'Medium from', 'A score from here is medium, and low below it.')}
          {number('minCoverage', 'Coverage a release needs (%)', '0 asks for none.')}
        </Box>
      </Card>
      <Card title="Bugs and keeping">
        <FormSwitch name="autoBugs" label="Raise a bug by itself when a test fails on the main branch" disabled={locked} />
        <FormSwitch name="codeGate" label="A failed gate of the code scanner stands in the way of a release" disabled={locked} />
        <Box sx={{ ...grid, mt: 1 }}>
          {number('errorBugs', 'Times an app shows an error before it becomes a bug', '0 for never. Logs tells of the errors of your apps.')}
          {number('keepDays', 'Days to keep runs from CI', '0 keeps them for ever. Bugs always stay.')}
        </Box>
      </Card>
      <Card title="Board columns">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>
          How many cards each column of the test case board should hold. A full column asks before it takes one more. The columns themselves are under Lists.
        </Typography>
        <Box sx={grid}>
          {stages.map((s) => number(`columnLimits.${s.value}`, s.label, '0 for no limit.'))}
        </Box>
      </Card>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center' }}>
        {!locked && <FormSubmit />}
        {saved.updatedAt && <Typography variant="caption" color="text.secondary">Changed {formatDateTime(saved.updatedAt)} by {saved.updatedBy}</Typography>}
      </Stack>
    </Form>
  );
}

export function Settings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<SavedSettings>(`${orgApi(org.slug)}/tests-settings`);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="How release confidence is worked out, and what happens to results." />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && <SettingsForm key={data.version} saved={data} reload={reload} />}
    </Stack>
  );
}
