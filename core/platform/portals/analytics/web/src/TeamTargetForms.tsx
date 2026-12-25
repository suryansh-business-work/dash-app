import { FormAutocomplete, FormDialog, FormNumber, FormRows, FormStaff, FormSwitch, FormText, notifySuccess, request, rules, usePortal, useSchemaForm, y, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { analyticsApi } from './api.ts';
import { monthName, thisMonth } from './format.ts';
import { halves } from './Shared.tsx';
import type { Reminders, TargetsAnswer, TeamTarget } from './teamApi.ts';

type Done = Readonly<{ onClose: () => void; onSaved: () => void }>;

const FIGURE = 'Use a number from 0 up, or leave it empty';
const figure = () => y.number().nullable().default(null).typeError(FIGURE).min(0, FIGURE).max(1e12, 'This number is too large');
const percent = () => rules.whole(0, 100, 'Use 0 to 100.');

const goalSchema = y.object({
  id: y.string().defined(),
  title: y.string().trim().required('Say what is to be reached').max(120),
  description: rules.text(1000),
  target: figure(),
  unit: rules.text(40),
});
const targetSchema = y.object({
  person: y.string().required('Choose who it is for'),
  month: y.string().required('Choose a month').matches(/^20\d\d-(0[1-9]|1[0-2])$/, 'Write a month like 2026-11'),
  goals: y.array(goalSchema).defined(),
  notes: rules.text(2000),
});
const noGoal = () => ({ id: '', title: '', description: '', target: null as number | null, unit: '' });

/** "10 deals". */
export const goalFigure = (g: { target: number | null; unit: string }) => [g.target?.toLocaleString(), g.unit].filter(Boolean).join(' ');

/** Assigning a target, or changing the goals of one nobody reported on yet. */
export function TargetDialog({ target, used, onClose, onSaved }: Done & Readonly<{ target?: TeamTarget; used: TargetsAnswer['usedGoals'] }>) {
  const { org } = usePortal();
  const form = useSchemaForm(targetSchema, {
    defaultValues: { person: target?.person ?? '', month: target?.month ?? thisMonth(), goals: target?.goals ?? [noGoal()], notes: target?.notes ?? '' },
    onSubmit: async ({ person, month, goals, notes }) => {
      if (target) await request(analyticsApi(org.slug, `team-targets/${target.id}`), { method: 'PUT', body: { version: target.version, goals, notes } });
      else await request(analyticsApi(org.slug, 'team-targets'), { method: 'POST', body: { person, month, goals, notes } });
      notifySuccess(target ? 'Target saved.' : 'Target assigned. The person gets a mail.');
      onClose();
      onSaved();
    },
  });
  const choices = (key: 'title' | 'unit') => [...new Set(used.map((g) => g[key]).filter(Boolean))].map((value) => ({ value, label: value }));
  return (
    <FormDialog
      title={target ? `Goals of ${target.name} for ${monthName(target.month)}` : 'Assign a target'}
      description={target ? 'The goals stay as they are once the person has reported.' : 'One target for each person and month. Word the goals and choose the units as your team measures them.'}
      submitLabel={target ? 'Save goals' : 'Assign target'}
      maxWidth="md"
      form={form}
      onClose={onClose}
    >
      {!target && (
        <Box sx={halves}>
          <FormStaff name="person" label="For" hint="Somebody who may open Analytics here." />
          <FormText name="month" label="Month" type="month" slotProps={{ inputLabel: { shrink: true } }} />
        </Box>
      )}
      <FormRows name="goals" label="Goal" addLabel="Add a goal" newRow={noGoal} min={1} max={20} reorderable>
        {(nameOf) => (
          <Stack spacing={1.5}>
            <FormAutocomplete freeSolo name={nameOf('title')} label="What to reach" options={choices('title')} placeholder="Like Deals won" />
            <Box sx={halves}>
              <FormNumber name={nameOf('target')} label="Figure" hint="Empty for a goal without a number." />
              <FormAutocomplete freeSolo name={nameOf('unit')} label="Unit" options={choices('unit')} placeholder="Like deals, hours or %" />
            </Box>
            <FormText name={nameOf('description')} label="More about it" multiline minRows={2} />
          </Stack>
        )}
      </FormRows>
      <MoreFields title={t('Notes')}>
        <Stack spacing={2}>
          <FormText name="notes" label="Notes for the person" multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** What the dialogs over one target do: send `body` with the version that was read, say so, and close. */
function useStep({ target, onClose, onSaved }: Done & Readonly<{ target: TeamTarget }>, step: 'report' | 'review' | 'reopen', said: string) {
  const { org } = usePortal();
  return async (body: object) => {
    await request(analyticsApi(org.slug, `team-targets/${target.id}/${step}`), { method: 'POST', body: { version: target.version, ...body } });
    notifySuccess(said);
    onClose();
    onSaved();
  };
}
type OneTarget = Done & Readonly<{ target: TeamTarget }>;

export const reportSchema = y.object({
  percent: percent(),
  outcomes: y.array(y.object({ goal: y.string().defined(), reached: figure(), note: rules.text(2000) })).defined(),
  comment: rules.text(5000).test('told', 'Say what you achieved, on a goal or here', (comment, { parent }) => {
    const outcomes = parent.outcomes as Array<{ reached: number | null; note: string }>;
    return Boolean(comment) || outcomes.some((o) => o.note || typeof o.reached === 'number');
  }),
});

/** The person's own report, until it is reviewed. */
export function ReportDialog(props: OneTarget) {
  const { target } = props;
  const before = target.report;
  const last = target.history.at(-1);
  const form = useSchemaForm(reportSchema, {
    defaultValues: {
      percent: String(before?.percent ?? ''),
      outcomes: target.goals.map((g) => before?.outcomes.find((o) => o.goal === g.id) ?? { goal: g.id, reached: null, note: '' }),
      comment: before?.comment ?? '',
    },
    onSubmit: useStep(props, 'report', 'Report sent. You can correct it until it is reviewed.'),
  });
  return (
    <FormDialog title={`Report for ${monthName(target.month)}`} description="Say how far you came. Until it is reviewed, sending it again replaces it." submitLabel={before ? 'Send again' : 'Send report'} form={form} onClose={props.onClose}>
      {last?.did === 'reopened' && <Alert severity="info">{`Opened again: ${last.note}`}</Alert>}
      <FormNumber name="percent" label="Done in all (%)" hint="0 to 100, over all goals." />
      {target.goals.map((g, i) => (
        <Box key={g.id} role="group" aria-label={g.title} sx={{ border: 1, borderColor: 'divider', borderRadius: 1, p: 1.5 }}>
          <Typography variant="subtitle2" sx={{ mb: 1.5 }}>{g.title}</Typography>
          <Stack spacing={1.5}>
            {g.target !== null && <FormNumber name={`outcomes.${i}.reached`} label="Reached" hint={`The goal is ${goalFigure(g)}.`} />}
            <FormText name={`outcomes.${i}.note`} label="What you achieved" multiline minRows={2} />
          </Stack>
        </Box>
      ))}
      <FormText name="comment" label="Anything else" multiline minRows={2} />
    </FormDialog>
  );
}

const reviewSchema = y.object({ percent: percent(), comment: rules.text(2000) });

export function ReviewDialog(props: OneTarget) {
  const { target } = props;
  const form = useSchemaForm(reviewSchema, {
    defaultValues: { percent: String(target.percent), comment: '' },
    onSubmit: useStep(props, 'review', 'Reviewed. The month is closed.'),
  });
  return (
    <FormDialog
      title={`Review ${target.name}, ${monthName(target.month)}`} submitLabel="Finish review" maxWidth="xs" form={form} onClose={props.onClose}
      description="This closes the month: the report can be corrected only after you open it again."
    >
      <FormNumber name="percent" label="Counts as done (%)" hint={`${target.name} reported ${target.percent}%.`} />
      <FormText name="comment" label="Comment for the person" multiline minRows={3} />
    </FormDialog>
  );
}

const WHY = 'Say why it is opened again';
const reopenSchema = y.object({ reason: rules.text(500).required(WHY).min(3, WHY) });

export function ReopenDialog(props: OneTarget) {
  const form = useSchemaForm(reopenSchema, { defaultValues: { reason: '' }, onSubmit: useStep(props, 'reopen', 'Opened again. It waits for a review.') });
  return (
    <FormDialog
      title={`Open ${monthName(props.target.month)} again`} submitLabel="Open again" maxWidth="xs" form={form} onClose={props.onClose}
      description="The review is taken back and the person may correct the report."
    >
      <FormText name="reason" label="Why" hint="The history keeps it, and the person reads it." multiline minRows={2} />
    </FormDialog>
  );
}

const reminderSchema = y.object({ enabled: y.boolean().defined(), daysBefore: rules.whole(1, 15), daysAfter: rules.whole(0, 15) });

/** When people are reminded to report. */
export function RemindersDialog({ reminders, onClose, onSaved }: Done & Readonly<{ reminders: Reminders }>) {
  const { org } = usePortal();
  const form = useSchemaForm(reminderSchema, {
    defaultValues: { enabled: reminders.enabled, daysBefore: String(reminders.daysBefore), daysAfter: String(reminders.daysAfter) },
    onSubmit: async (body) => {
      await request(analyticsApi(org.slug, 'team-targets/settings'), { method: 'PUT', body });
      notifySuccess('Reminders saved.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title="Reminders" description="People whose report is missing get one mail a day, from 9 in the morning in your organization’s time zone." maxWidth="xs" form={form} onClose={onClose}>
      <FormSwitch name="enabled" label="Remind people to report" />
      <FormNumber name="daysBefore" label="Last days of the month" hint="Reminders start this many days before it ends: 1 to 15." />
      <FormNumber name="daysAfter" label="First days of the next month" hint="And go on for this many: 0 to 15." />
    </FormDialog>
  );
}
