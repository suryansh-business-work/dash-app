/** How the warm-up grows: how many mails a day, how fast, when, in which languages, and when it stops itself. */
import {
  Card, errorMessage, Form, formatDateTime, FormAutocomplete, FormCheckboxes, FormNumber, FormSubmit, FormSwitch, FormText, notifySuccess, SectionHeader, useApi, useChoices, useConfirm, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Loading, Problem } from './common.tsx';
import { warmupPlanSchema } from './schemas.ts';
import { planPath, renewTag, savePlan, type Plan } from './warmupApi.ts';

const zones = (): string[] => {
  const all = typeof Intl.supportedValuesOf === 'function' ? Intl.supportedValuesOf('timeZone') : [];
  return ['UTC', ...all.filter((z) => z !== 'UTC')];
};

function Settings({ plan, onSaved }: Readonly<{ plan: Plan; onSaved: () => void }>) {
  const { org } = usePortal();
  const languages = useChoices('warmup-mailboxes', 'languages');
  const form = useSchemaForm(warmupPlanSchema, {
    defaultValues: {
      startPerDay: String(plan.startPerDay), rampPerDay: String(plan.rampPerDay), maxPerDay: String(plan.maxPerDay), replyRate: String(plan.replyRate), weekdaysOnly: plan.weekdaysOnly,
      windowStart: plan.windowStart, windowEnd: plan.windowEnd, timezone: plan.timezone, label: plan.label, languages: plan.languages, pauseFailureRate: String(plan.pauseFailureRate),
    },
    onSubmit: async (values) => {
      await savePlan(org.slug, values);
      notifySuccess('The plan is saved. It counts from the next round.');
      onSaved();
    },
  });
  return (
    <Card title="Plan">
      <Form form={form} label="Warm-up plan">
        <Typography variant="body2" color="text.secondary">Every mailbox that is switched on follows this plan. A mailbox can have limits of its own.</Typography>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
          <FormNumber name="startPerDay" label="Emails on the first day" hint="1 to 100" />
          <FormNumber name="rampPerDay" label="More each day" hint="0 to 10" />
          <FormNumber name="maxPerDay" label="Most a day" hint="Up to 100" />
        </Stack>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
          <FormNumber name="replyRate" label="Answered (%)" hint="Of the mails a mailbox receives" />
          <FormNumber name="pauseFailureRate" label="Pause a mailbox at (% failed)" hint="When more of its last day failed than this" />
        </Stack>
        <FormSwitch name="weekdaysOnly" label="Weekdays only" hint="Send nothing on Saturday and Sunday." />
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
          <FormText name="windowStart" label="Sending starts" type="time" slotProps={{ inputLabel: { shrink: true } }} />
          <FormText name="windowEnd" label="Sending ends" type="time" slotProps={{ inputLabel: { shrink: true } }} />
        </Stack>
        <FormAutocomplete name="timezone" label="Time zone" options={zones().map((z) => ({ value: z, label: z }))} hint="The sending window follows this clock." />
        <FormText name="label" label="Gmail label" hint="Receiving mailboxes file the pool's mail under it." />
        <FormCheckboxes name="languages" label="Languages of the mails" options={languages.offered()} hint="Each mail is written in one of them." />
        <div><FormSubmit color="primary" busyLabel="Saving…">Save the plan</FormSubmit></div>
      </Form>
    </Card>
  );
}

function Tag({ plan, onDone }: Readonly<{ plan: Plan; onDone: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const [problem, setProblem] = useState<string | null>(null);
  const renew = async () => {
    if (!(await confirm({ title: 'Make a new tag?', message: 'New mail gets the new tag. Mail that was sent already is still found by its old tag.', confirmLabel: 'Make a new tag' }))) return;
    setProblem(null);
    try {
      await renewTag(org.slug);
      notifySuccess('New mail carries a new tag.');
      onDone();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  return (
    <Card title="Tag">
      <Stack spacing={1.25}>
        <Typography variant="body2" color="text.secondary">A short tag marks the pool's mail so the receiving mailboxes can find it again. Make a new one if the old one was seen by someone else.</Typography>
        <Typography variant="body2">Current tag: <strong>{plan.tag}</strong>{plan.updatedAt && ` · plan changed ${formatDateTime(plan.updatedAt)}`}</Typography>
        {problem && <Alert severity="error">{problem}</Alert>}
        <div><Button variant="outlined" onClick={() => void renew()}>Make a new tag</Button></div>
      </Stack>
    </Card>
  );
}

export function WarmupPlan() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<Plan>(planPath(org.slug));
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  return (
    <Stack spacing={2}>
      <SectionHeader title="Plan" description="A mailbox starts small and sends a little more each day, so providers learn to trust it." />
      <Settings key={data.updatedAt} plan={data} onSaved={reload} />
      <Tag plan={data} onDone={reload} />
    </Stack>
  );
}
