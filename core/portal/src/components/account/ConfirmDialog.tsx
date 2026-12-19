import { Alert, Button, Dialog, DialogActions, DialogContent, DialogContentText, DialogTitle, MenuItem, Stack, TextField } from '@mui/material';
import { useState, type ReactNode } from 'react';
import type { AnyObjectSchema } from 'yup';
import type { Method, Proof } from '../../../server/account/schemas.ts';
import type { TwoFactorView } from '../../../server/account/twoFactor.ts';
import { api, useApi } from '../../api.ts';
import { proofForm } from '../../forms/account.ts';
import { FormError } from '../login/fields.tsx';
import { useAccountForm } from './useAccountForm.ts';

export const METHOD_LABELS: Record<Method, string> = { app: 'Authenticator app', message: 'Code by message', recovery: 'Recovery code' };

/** How this person can prove the second step, their app first. Empty: it is off. */
export function methodsOf(view: TwoFactorView): Method[] {
  return [...(view.app ? ['app'] : []), ...(view.message ? ['message'] : []), ...(view.app || view.message ? (view.recoveryLeft > 0 ? ['recovery'] : []) : [])] as Method[];
}

type Props<T> = Readonly<{
  title: string; text?: ReactNode; action: string; danger?: boolean;
  /** What else the request takes, with the fields for it. */
  extra?: { schema: AnyObjectSchema; values: T; fields: (form: ReturnType<typeof useAccountForm<any>>) => ReactNode };
  onConfirm: (values: T & Proof) => Promise<unknown>;
  onClose: () => void;
}>;

/** Asks for the password, and for a code when the second step is on, before something important changes. */
export function ConfirmDialog<T extends object = object>(props: Props<T>) {
  const { data, error } = useApi<TwoFactorView>('/profile/two-factor');
  return (
    <Dialog open onClose={props.onClose} fullWidth maxWidth="xs" aria-labelledby="confirm-title">
      <DialogTitle id="confirm-title">{props.title}</DialogTitle>
      {error && <DialogContent><Alert severity="error">{error}</Alert></DialogContent>}
      {data && <ConfirmForm {...props} view={data} />}
    </Dialog>
  );
}

function ConfirmForm<T extends object>({ text, action, danger = false, extra, onConfirm, onClose, view }: Props<T> & Readonly<{ view: TwoFactorView }>) {
  const methods = methodsOf(view);
  const [sent, setSent] = useState<{ challenge: string; sentTo: string } | null>(null);
  const [sending, setSending] = useState(false);
  const [sendProblem, setSendProblem] = useState<string | null>(null);
  const schema = extra ? proofForm.concat(extra.schema) : proofForm;
  const start = { currentPassword: '', ...(methods[0] ? { method: methods[0], code: '' } : {}), ...extra?.values };
  const form = useAccountForm<Record<string, unknown>>(schema, start, async (values) => {
    await onConfirm({ ...values, ...(sent && values.method === 'message' ? { challenge: sent.challenge } : {}) } as unknown as T & Proof);
  });
  const method = form.form.watch('method') as Method | undefined;

  const send = async () => {
    setSending(true);
    setSendProblem(null);
    try {
      setSent(await api('/profile/confirm/code', { method: 'POST', body: {} }));
    } catch (error) {
      setSendProblem(error instanceof Error ? error.message : 'The code could not be sent');
    } finally {
      setSending(false);
    }
  };

  return (
    <form onSubmit={form.onSubmit} noValidate>
      <DialogContent sx={{ pt: 0 }}>
        <Stack spacing={2.5}>
          {text && <DialogContentText component="div">{text}</DialogContentText>}
          {extra?.fields(form)}
          <TextField label="Current password" type="password" autoComplete="current-password" {...form.field('currentPassword')} />
          {methods.length > 1 && (
            <TextField select label="Confirm with" value={method ?? ''} onChange={(event) => form.form.setValue('method', event.target.value)}>
              {methods.map((id) => <MenuItem key={id} value={id}>{METHOD_LABELS[id]}</MenuItem>)}
            </TextField>
          )}
          {method === 'message' && (
            <Stack spacing={1}>
              <Button variant="outlined" onClick={() => void send()} disabled={sending}>{sent ? 'Send another code' : 'Send me a code'}</Button>
              {sent && <Alert severity="info" role="status">We sent a code to {sent.sentTo}.</Alert>}
              {sendProblem && <Alert severity="error">{sendProblem}</Alert>}
            </Stack>
          )}
          {method && (
            <TextField
              label={method === 'recovery' ? 'Recovery code' : '6-digit code'} autoComplete="one-time-code" {...form.field('code')}
              slotProps={{ htmlInput: { inputMode: method === 'recovery' ? 'text' : 'numeric', autoCapitalize: 'none', spellCheck: false } }}
            />
          )}
          <FormError>{form.problem}</FormError>
        </Stack>
      </DialogContent>
      <DialogActions sx={{ px: 3, pb: 2.5 }}>
        <Button onClick={onClose} disabled={form.busy}>Cancel</Button>
        <Button type="submit" variant="contained" color={danger ? 'error' : 'primary'} disabled={form.busy}>{form.busy ? 'Checking…' : action}</Button>
      </DialogActions>
    </form>
  );
}
