/** Has the AI read the proof a customer sent, and shows what stands on it beside the case. It is advice: a person decides. */
import { errorMessage, formatDate, formatMoney, StatusChip, usePortal, type Tone } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Rows, Status } from './common.tsx';
import { readProof, type ProofReading } from './desk.ts';

const FITS: Record<string, { label: string; tone: Tone }> = { yes: { label: 'Fits', tone: 'good' }, no: { label: 'Does not fit', tone: 'bad' }, unknown: { label: 'Cannot tell', tone: 'neutral' } };
const OUTCOMES: Record<string, string> = { paid: 'The proof says it was paid.', failed: 'The proof says it failed.', pending: 'The proof says it is still on its way.', unclear: 'The proof does not say what became of it.' };

export function ProofReader({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [read, setRead] = useState<ProofReading | null>(null);
  const run = async () => {
    setBusy(true);
    setError('');
    try {
      setRead(await readProof(org.slug, id));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Stack spacing={1} sx={{ mt: 1 }}>
      <Button size="small" color="inherit" disabled={busy} onClick={() => void run()} sx={{ alignSelf: 'flex-start' }}>{busy ? 'Reading…' : 'Read it with AI'}</Button>
      <Typography variant="caption" color="text.secondary">The files go to the AI your organization connected. It only advises; you decide.</Typography>
      {error && <Alert severity="error">{error}</Alert>}
      {read && <Reading read={read} />}
    </Stack>
  );
}

function Reading({ read: r }: Readonly<{ read: ProofReading }>) {
  const amount = r.amount.said === null ? '—' : r.amount.currency ? `${r.amount.currency} ${r.amount.said}` : String(r.amount.said);
  const rows = [
    { what: 'Amount', said: amount, expected: formatMoney(r.amount.expected), match: r.amount.match },
    { what: 'Date', said: r.date.said ? formatDate(r.date.said) : '—', expected: r.date.expected ? formatDate(r.date.expected) : '—', match: r.date.match },
    { what: 'Reference', said: r.reference.said.join(', ') || '—', expected: r.reference.expected.join(', ') || '—', match: r.reference.match },
  ];
  return (
    <Stack spacing={1} role="status">
      <Typography variant="body2">{OUTCOMES[r.outcome]}</Typography>
      <Rows
        label="What the AI read" rows={rows} keyOf={(x) => x.what} empty=""
        columns={[{ label: 'What', value: (x) => x.what }, { label: 'On the proof', value: (x) => x.said }, { label: 'Here', value: (x) => x.expected }, { label: 'Result', value: (x) => <StatusChip {...FITS[x.match]!} /> }]}
      />
      {r.found && <Typography variant="body2" component="div">{`A payment here has this reference: ${r.found.reference} `}<Status value={r.found.status} /></Typography>}
      {r.unread.map((f) => <Typography key={f.name} variant="body2">{`${f.name} was not read. ${f.why}`}</Typography>)}
    </Stack>
  );
}
