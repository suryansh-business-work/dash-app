/** AI care advice for one garment at the counter: which stages, how hot, what can go wrong, and what to tell the customer. */
import { errorMessage, Loading } from '@dashapp/platform-ui';
import AutoAwesome from '@mui/icons-material/AutoAwesomeOutlined';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import type { Advice } from '../api.ts';
import { send, useDesk, useLabels } from '../common.tsx';

type Shown = { advice?: Advice; problem?: string };

function Answer({ shown }: Readonly<{ shown: Shown }>) {
  const stage = useLabels('items', 'stage').label;
  if (shown.problem) return <Alert severity="info">AI care advice is not available now. {shown.problem}</Alert>;
  if (!shown.advice) return <Loading label="Asking for advice" />;
  const a = shown.advice;
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2"><strong>Stages:</strong> {a.stages.map(stage).join(', ') || 'None named'}</Typography>
      {a.maxTemp > 0 && <Typography variant="body2"><strong>Hottest wash:</strong> {a.maxTemp} °C</Typography>}
      {a.warnings.length > 0 && (
        <Stack component="ul" aria-label="Warnings" sx={{ m: 0, pl: 3 }}>
          {a.warnings.map((w) => <Typography component="li" variant="body2" key={w}>{w}</Typography>)}
        </Stack>
      )}
      {a.customerNote && <Alert severity="warning">Tell the customer: {a.customerNote}</Alert>}
      <Typography variant="caption" color="text.secondary">Advice written by AI. Check the care label before you treat the garment.</Typography>
    </Stack>
  );
}

export function CareAdvice({ line }: Readonly<{ line: { garment: string; fabric: string; remarks: string[] } }>) {
  const { api } = useDesk('counter');
  const id = useId();
  const [shown, setShown] = useState<Shown | null>(null);
  const ask = () => {
    setShown({});
    send<Advice>('POST', api('care'), { garment: line.garment, fabric: line.fabric, remarks: line.remarks, notes: '' })
      .then((advice) => setShown({ advice }), (error: unknown) => setShown({ problem: errorMessage(error) }));
  };
  return (
    <>
      <Button color="inherit" variant="outlined" startIcon={<AutoAwesome />} disabled={!line.garment} onClick={ask}>AI care advice</Button>
      <Dialog open={shown !== null} onClose={() => setShown(null)} aria-labelledby={id} fullWidth maxWidth="sm">
        <DialogTitle id={id}>Care advice</DialogTitle>
        <DialogContent>{shown && <Answer shown={shown} />}</DialogContent>
        <DialogActions><Button color="inherit" onClick={() => setShown(null)}>Close</Button></DialogActions>
      </Dialog>
    </>
  );
}
