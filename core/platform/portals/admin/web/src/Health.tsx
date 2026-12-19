/**
 * The health of a person's account: a score that starts at 100, and every time points were given or taken, why, and
 * what became of them. Owners and admins change it; the person sees all of it.
 */
import { Card, Empty, FormDialog, FormRadio, FormText, formatDateTime, Loading, notifySuccess, Problem, ScoreRing, StatusChip, useApi, usePortal, useSchemaForm, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { changePoints, healthPath, removePoints, type Entry, type Health } from './api.ts';
import { useManager } from './common.tsx';
import { ReasonField } from './forms.tsx';
import { WhyDialog } from './MemberDialogs.tsx';
import { pointsSchema } from './schemas.ts';

const BAND: Record<Health['band'], { label: string; tone: Tone }> = { good: { label: 'Good', tone: 'good' }, fair: { label: 'Fair', tone: 'warn' }, low: { label: 'Low', tone: 'bad' } };
const APPEAL: Record<string, { label: string; tone: Tone }> = { pending: { label: 'Appeal waiting', tone: 'warn' }, accepted: { label: 'Appeal accepted', tone: 'good' }, denied: { label: 'Appeal denied', tone: 'bad' } };
export const signed = (points: number) => (points > 0 ? `+${points}` : `−${Math.abs(points)}`);

type Done = Readonly<{ email: string; onClose: () => void; onDone: () => void }>;

/** Gives or takes points, or corrects what was given before; shows the score it makes. */
function PointsDialog({ health, entry, email, onClose, onDone }: Done & Readonly<{ health: Health; entry: Entry | null }>) {
  const { org } = usePortal();
  const form = useSchemaForm(pointsSchema, {
    defaultValues: { way: (entry?.points ?? -1) < 0 ? 'take' : 'give', points: String(Math.abs(entry?.points ?? 5)), reason: entry?.reason ?? '' },
    onSubmit: async ({ way, points, reason }) => {
      await changePoints(org.slug, email, entry?.id ?? null, { points: way === 'take' ? -points : points, reason });
      notifySuccess(entry ? 'Points corrected.' : 'Points saved.');
      onDone();
    },
  });
  const typed = Number(form.watch('points')) || 0;
  const sum = health.sum - (entry?.points ?? 0) + (form.watch('way') === 'take' ? -typed : typed);
  const next = Math.min(health.base, Math.max(0, health.base + sum));
  return (
    <FormDialog
      title={entry ? `Correct ${entry.number}` : 'Give or take points'}
      description={`The score is ${health.score} of ${health.base} now. ${email} sees the points and the reason.`}
      submitLabel={entry ? 'Save the correction' : 'Save points'}
      form={form}
      onClose={onClose}
    >
      <FormRadio name="way" label="What to do" row options={[{ value: 'take', label: 'Take points' }, { value: 'give', label: 'Give points' }]} />
      <FormText name="points" label="Points" type="number" hint={`The score becomes ${next} of ${health.base}.`} slotProps={{ htmlInput: { min: 1, max: 100 } }} />
      <ReasonField hint="The person reads this." />
    </FormDialog>
  );
}

function Line({ entry, onCorrect, onRemove }: Readonly<{ entry: Entry; onCorrect: (() => void) | null; onRemove: () => void }>) {
  const { removed, appeal } = entry;
  const last = entry.was.at(-1);
  const appealed = appeal && APPEAL[appeal.status];
  return (
    <Stack component="li" direction="row" sx={{ columnGap: 2, rowGap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
      <Typography component={removed ? 'del' : 'span'} sx={{ minWidth: 48, fontWeight: 700, fontVariantNumeric: 'tabular-nums', color: removed ? 'text.secondary' : undefined }}>{signed(entry.points)}</Typography>
      <Stack sx={{ flex: '1 1 240px', minWidth: 0 }}>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{entry.reason}</Typography>
        <Typography variant="caption">{`${entry.number} · ${formatDateTime(entry.at)} · ${entry.by}`}</Typography>
        {last && <Typography variant="caption">{`Corrected ${formatDateTime(last.at)} by ${last.by}. Before: ${signed(last.points)}, ${last.reason}`}</Typography>}
        {removed && <Typography variant="caption">{`No longer counts since ${formatDateTime(removed.at)} (${removed.by}): ${removed.reason}`}</Typography>}
        {appeal?.note && <Typography variant="caption">{`${appeal.number}: ${appeal.note}`}</Typography>}
      </Stack>
      {appealed && <StatusChip label={appealed.label} tone={appealed.tone} />}
      {removed && <StatusChip label="Taken back" />}
      {onCorrect && !removed && (
        <Stack direction="row">
          <Button size="small" color="inherit" onClick={onCorrect} aria-label={`Correct ${entry.number}`}>Correct</Button>
          <Button size="small" color="error" onClick={onRemove} aria-label={`Take back ${entry.number}`}>Take back</Button>
        </Stack>
      )}
    </Stack>
  );
}

type Open = { what: 'points'; entry: Entry | null } | { what: 'remove'; entry: Entry };

export function PersonHealth({ email }: Readonly<{ email: string }>) {
  const { org, session } = usePortal();
  const answer = useApi<Health>(healthPath(org.slug, email));
  const [open, setOpen] = useState<Open | null>(null);
  const own = session.user.email.toLowerCase() === email;
  const manages = useManager();
  const health = answer.data;
  if (answer.error && !health) return <Problem error={answer.error} retry={answer.reload} />;
  if (!health) return <Loading />;
  const close = () => setOpen(null);
  const dialog = {
    email,
    onClose: close,
    onDone: () => {
      close();
      answer.reload();
    },
  };
  const band = BAND[health.band];
  return (
    <Stack spacing={1.5}>
      <Card title="Account health" action={manages && <Button size="small" variant="outlined" color="inherit" onClick={() => setOpen({ what: 'points', entry: null })}>Give or take points</Button>}>
        <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
          <ScoreRing score={health.score} size={72} label="Account health" />
          <Stack spacing={0.5} sx={{ alignItems: 'flex-start' }}>
            <StatusChip label={band.label} tone={band.tone} />
            <Typography variant="body2">{health.sum === 0 ? `Everyone starts with ${health.base} points.` : `Started with ${health.base}, ${signed(health.sum)} since.`}</Typography>
          </Stack>
        </Stack>
      </Card>
      <Card title="Points">
        {health.items.length === 0 ? <Empty>No points were given or taken yet.</Empty> : (
          <Stack component="ul" spacing={2} sx={{ listStyle: 'none', p: 0, m: 0 }}>
            {health.items.map((entry) => <Line key={entry.id} entry={entry} onCorrect={manages ? () => setOpen({ what: 'points', entry }) : null} onRemove={() => setOpen({ what: 'remove', entry })} />)}
          </Stack>
        )}
        {own && health.items.length > 0 && <Typography variant="body2" color="text.secondary" sx={{ mt: 2 }}>Do you think points were taken wrongly? Send an appeal to your organization and write the number (P-…) in it.</Typography>}
      </Card>
      {open?.what === 'points' && <PointsDialog health={health} entry={open.entry} {...dialog} />}
      {open?.what === 'remove' && (
        <WhyDialog
          title={`Take back ${open.entry.number}`}
          description={`The ${signed(open.entry.points)} points no longer count. They stay in the list with your reason.`}
          submitLabel="Take back"
          danger
          done="Points taken back."
          onSubmit={(reason) => removePoints(org.slug, email, open.entry.id, reason)}
          {...dialog}
        />
      )}
    </Stack>
  );
}
