/** My targets: what HR set for each month, my report on it, and HR's review. */
import { Card, FormDialog, FormField, FormNumber, FormRows, FormText, formatDate, KeyValues, SectionHeader, SliderField, useApi, usePortal, useSchemaForm, type PortalRecord, t } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { jsonList, minePath, num, str, submitTarget, type Achievement, type Mine } from './api.ts';
import { Empty, Loading, Problem, Status, More } from './common.tsx';
import { targetSchema } from './schemas.ts';

/** Until HR reviews a target, its report can be sent again. */
export const canReport = (t: PortalRecord): boolean => t.values.status === 'assigned' || t.values.status === 'submitted';

/** The goals of a target ("Calls: 200 calls" on a line) with what was reached of each ("Calls: 180 of 200 calls"). */
export function goalsOf(t: PortalRecord): Array<{ name: string; aim: string; reached: number | null }> {
  const split = (text: unknown) => str(text).split('\n').filter((l) => l.includes(':')).map((l) => ({ name: l.slice(0, l.lastIndexOf(':')).trim(), rest: l.slice(l.lastIndexOf(':') + 1).trim() }));
  const said = new Map(split(t.values.goalResults).map((r) => [r.name, Number.parseFloat(r.rest)]));
  return split(t.values.goals).map((g) => ({ name: g.name, aim: g.rest, reached: said.get(g.name) ?? null }));
}

/** How much of the goals is done, each up to all of it and all counting the same. */
export function shareOf(goals: Array<{ aim: string; reached: number }>): number {
  const parts = goals.map((g) => Math.min(1, g.reached / Number.parseFloat(g.aim)));
  return Math.round((parts.reduce((a, b) => a + b, 0) / parts.length) * 100);
}

export function Targets({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const mine = useApi<Mine>(minePath(org.slug, 'targets'));
  const [reporting, setReporting] = useState<PortalRecord | null>(null);

  if (mine.loading && !mine.data) return <Loading />;
  if (mine.error && !mine.data) return <Problem error={mine.error} retry={mine.reload} />;
  const items = mine.data!.items;
  const open = items.filter((t) => t.values.status === 'assigned').length;

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={open ? `${open} target${open === 1 ? '' : 's'} waiting for your report.` : 'Your monthly targets and how they were reviewed.'} />
      {items.length === 0 && <Empty>HR has not set you any targets yet.</Empty>}
      {items.map((t) => {
        const v = t.values;
        const goals = goalsOf(t);
        return (
          <Card key={t.id} title={`${str(v.title)} · ${str(v.month)}`} action={<Status value={v.status} />}>
            <Stack spacing={1}>
              {str(v.goal) && <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{str(v.goal)}</Typography>}
              <KeyValues
                columns={3}
                items={[
                  ['Due', str(v.dueDate) ? formatDate(str(v.dueDate)) : null],
                  ['Target value', num(v.targetValue)],
                  ['Achieved', num(v.achievedValue)],
                  ['My assessment', num(v.selfPercent) === null ? null : `${num(v.selfPercent)}%`],
                  ['Completion (HR)', num(v.completionPercent) === null ? null : `${num(v.completionPercent)}%`],
                  ['HR\'s note', str(v.reviewNote)],
                ]}
              />
              {goals.length > 0 && (
                <div>
                  <Typography variant="caption" color="text.secondary">Goals</Typography>
                  <KeyValues columns={3} items={goals.map((g) => [g.name, g.reached === null ? g.aim : `${g.reached} of ${g.aim}`])} />
                </div>
              )}
              {str(v.selfComment) && (
                <div>
                  <Typography variant="caption" color="text.secondary">My report</Typography>
                  <Typography variant="body2" sx={{ whiteSpace: 'pre-line' }}>{str(v.selfComment)}</Typography>
                </div>
              )}
              {canReport(t) && (
                <div><Button variant={v.status === 'assigned' ? 'contained' : 'outlined'} color="inherit" size="small" onClick={() => setReporting(t)}>{v.status === 'assigned' ? 'Report progress' : 'Correct my report'}</Button></div>
              )}
            </Stack>
          </Card>
        );
      })}
      {reporting && (
        <SubmitTargetDialog
          target={reporting}
          onClose={() => setReporting(null)}
          onDone={() => {
            setReporting(null);
            mine.reload();
          }}
        />
      )}
    </Stack>
  );
}

export function SubmitTargetDialog({ target, onClose, onDone }: Readonly<{ target: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const v = target.values;
  const goals = goalsOf(target);
  const form = useSchemaForm(targetSchema, {
    defaultValues: {
      selfPercent: num(v.selfPercent) ?? 0,
      achievedValue: String(num(v.achievedValue) ?? ''),
      selfComment: str(v.reportNote) || str(v.selfComment),
      achievements: jsonList<Achievement>(v.achievements),
      goalResults: goals.map((g) => ({ goal: g.name, achieved: String(g.reached ?? '') })),
    },
    onSubmit: async (values) => {
      await submitTarget(org.slug, target.id, { ...values, version: target.version });
      onDone();
    },
  });

  const typed = form.watch('goalResults');
  const share = goals.length > 0 ? shareOf(goals.map((g, i) => ({ aim: g.aim, reached: Number(typed[i]?.achieved) || 0 }))) : null;
  return (
    <FormDialog
      title="Report progress"
      description={`${str(v.title)} for ${str(v.month)}. You can correct it until HR reviews it.`}
      submitLabel="Send to HR"
      busyLabel="Sending…"
      form={form}
      onClose={onClose}
    >
      <FormField<number> name="selfPercent">{({ value, onChange }) => <SliderField label="How much is done" value={value} onChange={onChange} min={0} max={100} unit="%" />}</FormField>
      {goals.map((g, i) => <FormNumber key={g.name} name={`goalResults.${i}.achieved`} label={g.name} hint={`Goal: ${g.aim}`} />)}
      {share !== null && <Typography variant="body2" color="text.secondary">By these numbers {share}% of your goals is done.</Typography>}
      <FormText name="selfComment" label="What you achieved" multiline minRows={3} />
      <More title={t('Achievements')}>
        {(goals.length === 0 || num(v.targetValue) !== null) && <FormNumber name="achievedValue" label="Achieved value" />}
        <FormRows<Achievement> name="achievements" label="Achievements" newRow={() => ({ title: '', details: '' })} rowTitle={(_, i) => `Achievement ${i + 1}`} addLabel="Add an achievement" max={30}>
          {(nameOf) => (
            <Stack spacing={1}>
              <FormText name={nameOf('title')} label="Achievement" />
              <FormText name={nameOf('details')} label="Details" multiline />
            </Stack>
          )}
        </FormRows>
      </More>
    </FormDialog>
  );
}
