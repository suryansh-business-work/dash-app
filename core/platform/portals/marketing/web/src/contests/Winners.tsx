/** The winners of a contest, or of a finished month or year of a leaderboard: publishing, correcting and handing over. */
import { canManage, Card, FormDialog, FormStaff, FormText, formatDateTime, formatValue, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, useRun } from '../common.tsx';
import { askPublish, markGiven, publish, type Place, type Published } from './api.ts';
import { publishSchema } from './schemas.ts';

type Props = Readonly<{
  about: string;
  versions: Published[];
  /** Why nothing can be published yet; null when it can. */
  wait: string | null;
  onDone: () => void;
}>;

export function Winners({ about, versions, wait, onDone }: Props) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const [open, setOpen] = useState(false);
  const [busy, run] = useRun();
  const [last, ...older] = versions;
  const given = async (p: Place) => {
    if (await run(() => markGiven(org.slug, about, p.who, !p.given), p.given ? 'Noted as not handed over.' : 'Noted as handed over.')) onDone();
  };
  let label = manager ? 'Publish the winners' : 'Ask to publish the winners';
  if (last) label = manager ? 'Correct the result' : 'Ask for a correction';

  return (
    <Card title="Winners" action={wait === null && <Button variant={last ? 'outlined' : 'contained'} color={last ? 'inherit' : 'primary'} onClick={() => setOpen(true)}>{label}</Button>}>
      {!last && <Empty>{wait ?? 'The winners are not published yet. Only an owner or admin publishes them; everybody with the link sees them then.'}</Empty>}
      {last && (
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">Published {formatDateTime(last.createdAt)} by {last.by}{last.reason && `. Corrected: ${last.reason}`}</Typography>
          <Box component="ol" sx={{ listStyle: 'none', p: 0, m: 0 }}>
            {last.rows.map((p) => (
              <Box component="li" key={p.who} sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 1.5, py: 0.5, borderTop: 1, borderColor: 'divider' }}>
                <Typography sx={{ fontWeight: 650, minWidth: 28 }}>{p.rank}.</Typography>
                <Box sx={{ flexGrow: 1, minWidth: 160 }}>
                  <Typography sx={{ overflowWrap: 'anywhere' }}>{p.name}</Typography>
                  <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{[p.email, formatValue(p.score, 'number')].filter(Boolean).join(' · ')}</Typography>
                </Box>
                {p.reward && <Typography variant="body2">{p.reward}</Typography>}
                {p.reward && (
                  <FormControlLabel sx={{ minHeight: 44, mr: 0 }} label={p.given ? `Handed over by ${p.givenBy}` : 'Handed over'} control={<Checkbox checked={p.given} disabled={busy} onChange={() => void given(p)} />} />
                )}
              </Box>
            ))}
          </Box>
          {older.length > 0 && (
            <Box component="details">
              <Box component="summary" sx={{ cursor: 'pointer', py: 1.25 }}>Earlier versions ({older.length})</Box>
              {older.map((v) => (
                <Typography key={v.id} variant="body2" color="text.secondary" sx={{ py: 0.5 }}>
                  Version {v.version}, {formatDateTime(v.createdAt)} by {v.by}: {v.rows.map((p) => `${p.rank}. ${p.name}`).join(', ')}
                </Typography>
              ))}
            </Box>
          )}
        </Stack>
      )}
      {open && (
        <PublishDialog
          about={about}
          correction={Boolean(last)}
          manager={manager}
          onClose={() => setOpen(false)}
          onDone={() => {
            setOpen(false);
            onDone();
          }}
        />
      )}
    </Card>
  );
}

function PublishDialog({ about, correction, manager, onClose, onDone }: Readonly<{ about: string; correction: boolean; manager: boolean; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(publishSchema, {
    defaultValues: { correction, reason: '', reviewer: '' },
    onSubmit: async ({ reason, reviewer }) => {
      await (manager ? publish(org.slug, about, reason) : askPublish(org.slug, about, reason, reviewer));
      notifySuccess(manager ? 'Published.' : 'Waiting for approval.');
      onDone();
    },
  });
  return (
    <FormDialog
      title={correction ? 'Correct the result' : 'Publish the winners'}
      description={correction ? 'The order is made again and replaces what everybody sees. The version before stays on file.' : 'Everybody with the link sees the places with the names people picked or their initials.'}
      submitLabel={manager ? 'Publish' : 'Ask'}
      onClose={onClose}
      form={form}
    >
      {correction && <FormText name="reason" label="What was wrong" multiline minRows={2} />}
      {!manager && <FormStaff name="reviewer" label="Reviewer (optional)" hint="Empty: any owner or admin." />}
    </FormDialog>
  );
}
