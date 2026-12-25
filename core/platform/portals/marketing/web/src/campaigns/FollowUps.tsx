/** What happens by itself after a campaign: steps for the people who opened it, did not, clicked, or were not reached. */
import { canManage, Card, formatDateTime, FormDialog, FormNumber, FormSelect, FormText, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, FormRecord, Loading, plural, Problem, Status, useRun } from '../common.tsx';
import { followUpSchema } from '../schemas.ts';
import { addFollowup, followupsPath, removeFollowup, type FollowUp } from './api.ts';

const GROUPS: Record<string, string> = {
  reached: 'Everyone it reached', opened: 'People who opened it', 'not-opened': 'People who did not open it', clicked: 'People who clicked', converted: 'People who bought something or became a lead', failed: 'People it did not reach',
};
const ACTIONS: Record<string, string> = { sequence: 'Put them in a sequence', audience: 'Save them as an audience', notification: 'Send them an app notification' };
const what = (s: FollowUp) => (s.action === 'sequence' ? ACTIONS.sequence : `${ACTIONS[s.action]}: ${s.action === 'audience' ? s.name : s.title}`);

export function FollowUps({ campaign }: Readonly<{ campaign: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const steps = useApi<{ items: FollowUp[] }>(followupsPath(org.slug, campaign));
  const confirm = useConfirm();
  const [adding, setAdding] = useState(false);
  const [busy, run] = useRun();
  if (!steps.data) return steps.error ? <Problem error={steps.error} retry={steps.reload} /> : <Loading />;
  const { items } = steps.data;
  const remove = async (s: FollowUp) => {
    if (!(await confirm({ title: 'Remove this step?', message: s.status === 'waiting' ? 'It will not happen.' : 'What it did stays.', confirmLabel: 'Remove', destructive: true }))) return;
    await run(() => removeFollowup(org.slug, campaign, s.id), 'Step removed.');
    steps.reload();
  };
  return (
    <Card title="What happens next" action={manager && <Button variant="contained" disabled={items.length >= 10} onClick={() => setAdding(true)}>Add a step</Button>}>
      <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>Each step runs once, when its wait is over and every message is out.</Typography>
      {items.length === 0 && <Typography variant="body2">No steps yet.</Typography>}
      <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {items.map((s) => (
          <Box key={s.id} component="li" sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
            <Box sx={{ flexGrow: 1, minWidth: 200 }}>
              <Typography variant="body1">{GROUPS[s.group]}, after {plural(s.hours, 'hour', 'hours')}</Typography>
              <Typography variant="body2" color="text.secondary">{what(s)}</Typography>
              {s.result && <Typography variant="body2">{s.result}{s.doneAt ? `, ${formatDateTime(s.doneAt)}` : ''}</Typography>}
            </Box>
            <Status value={s.status} />
            {manager && <Button color="error" disabled={busy || s.status === 'running'} onClick={() => void remove(s)} aria-label={`Remove ${what(s)}`}>Remove</Button>}
          </Box>
        ))}
      </Stack>
      {adding && (
        <StepDialog
          campaign={campaign}
          onClose={() => setAdding(false)}
          onDone={() => {
            setAdding(false);
            steps.reload();
          }}
        />
      )}
    </Card>
  );
}


function StepDialog({ campaign, onClose, onDone }: Readonly<{ campaign: string; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(followUpSchema, {
    defaultValues: { group: 'not-opened', hours: '48', action: 'sequence', sequence: '', name: '', title: '', body: '', link: '' },
    onSubmit: async (step) => {
      await addFollowup(org.slug, campaign, step);
      onDone();
    },
  });
  const action = form.watch('action');
  return (
    <FormDialog title="Add a step" submitLabel="Add the step" onClose={onClose} form={form}>
      <FormSelect name="group" label="Who" options={choices(GROUPS)} />
      <FormNumber name="hours" label="Hours after the campaign started" hint="From 1 to 720. 48 is two days." />
      <FormSelect name="action" label="What happens" options={choices(ACTIONS)} />
      {action === 'sequence' && <FormRecord name="sequence" module="sequences" label="Sequence" />}
      {action === 'audience' && <FormText name="name" label="Name of the new audience" />}
      {action === 'notification' && (
        <>
          <FormText name="title" label="Notification title" />
          <FormText name="body" label="Notification text" multiline />
          <MoreFields title={t('More options')}>
            <FormText name="link" label="Link (optional)" />
          </MoreFields>
        </>
      )}
    </FormDialog>
  );
}
