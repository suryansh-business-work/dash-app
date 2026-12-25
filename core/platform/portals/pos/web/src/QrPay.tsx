/** Payment by QR at the counter: the customer scans it, pays exactly the bill, and the bill closes by itself. */
import { ApiError, errorMessage, notifyError, QrCode, useApi, usePolling } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import { useEffect, useState } from 'react';
import type { Approval, QrState, Sale } from './api.ts';
import { money, send, useDesk } from './common.tsx';
import { ApproveDialog } from './Dialogs.tsx';

const OVER: Readonly<Record<string, string>> = {
  failed: 'The code could not be made. Check the payment gateway in Integrations, or take the money another way.',
  ended: 'This code ended without a payment. Make a new one, or take the money another way.',
  review: 'A payment came that does not fit this bill. Check it at the gateway before you go on.',
};

function Shown({ code, onPaid, onClose }: Readonly<{ code: QrState; onPaid: (sale: Sale) => void; onClose: () => void }>) {
  const desk = useDesk();
  const state = useApi<QrState>(desk.url(`qr/${code.id}`));
  const now = state.data ?? code;
  const live = now.status === 'waiting' || now.status === 'open';
  usePolling(state.reload, { intervalMs: 3000, enabled: live });
  const paid = now.status === 'paid' ? now.sale as Sale : null;
  useEffect(() => { if (paid) onPaid(paid); }, [paid?.id]); // eslint-disable-line react-hooks/exhaustive-deps -- once for the bill
  const stop = async () => {
    try {
      if (live) await send('POST', desk.url(`qr/${code.id}/end`));
      onClose();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Dialog open>
      <DialogTitle>{`Scan to pay ${money(code.amount)}`}</DialogTitle>
      <DialogContent>
        <Stack spacing={2} sx={{ alignItems: 'center' }}>
          {now.url && <QrCode text={now.url} size={260} label={`QR code to pay ${money(code.amount)}`} />}
          {live
            ? <Alert severity="info">{now.url ? 'Waiting for the payment. The bill closes by itself.' : 'The code is being made.'}</Alert>
            : <Alert severity={paid ? 'success' : 'warning'}>{OVER[now.status] ?? 'Paid.'}</Alert>}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={() => void stop()}>{live ? 'Take the code back' : 'Close'}</Button></DialogActions>
    </Dialog>
  );
}

/** Asks for a code at `path` for `body`, with a manager's PIN where the server wants one, and shows it until it is paid. */
export function QrPay({ path, body, onPaid, onClose }: Readonly<{ path: string; body: object; onPaid: (sale: Sale) => void; onClose: () => void }>) {
  const desk = useDesk();
  const [code, setCode] = useState<QrState | null>(null);
  const [why, setWhy] = useState('');
  const start = async (approval?: Approval) => setCode(await send<QrState>('POST', desk.url(path), { ...body, ...(approval ? { approval } : {}) }));
  useEffect(() => {
    start().catch((e: unknown) => {
      if (e instanceof ApiError && e.status === 428) { setWhy(e.message); return; }
      notifyError(errorMessage(e));
      onClose();
    });
  }, []); // eslint-disable-line react-hooks/exhaustive-deps -- one code for each opening
  if (code) return <Shown code={code} onPaid={onPaid} onClose={onClose} />;
  return why ? <ApproveDialog why={why} onApprove={start} onClose={onClose} /> : null;
}
