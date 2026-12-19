import { Alert, Box, Button, Card, CardContent, Chip, Dialog, DialogActions, DialogContent, DialogTitle, Skeleton, Stack, TextField, Typography } from '@mui/material';
import { useState, type ReactNode } from 'react';
import type { Channel } from '../../../server/account/schemas.ts';
import type { TwoFactorView } from '../../../server/account/twoFactor.ts';
import { api, useApi } from '../../api.ts';
import { formatDate } from '../../dates.tsx';
import { confirmAppForm, confirmMessageForm } from '../../forms/account.ts';
import { monoFont } from '../../theme.ts';
import { ConfirmDialog } from '../account/ConfirmDialog.tsx';
import { useAccountForm } from '../account/useAccountForm.ts';
import { FormError } from '../login/fields.tsx';
import { QrPicture } from './QrPicture.tsx';
import { RecoveryCodes } from './RecoveryCodes.tsx';

type TurnedOn = { recoveryCodes: string[] | null; view: TwoFactorView };
type Step =
  | { kind: 'app' | 'app-off' | 'message-off' | 'recovery' }
  | { kind: 'message'; channel: Channel }
  | { kind: 'scan'; secret: string; uri: string }
  | { kind: 'code'; challenge: string; sentTo: string }
  | { kind: 'codes'; codes: string[] };

const post = <T,>(path: string, body: unknown) => api<T>(`/profile/two-factor/${path}`, { method: 'POST', body });

/** Turns the second step on and off. `onChanged`: something is on now that was not, or the other way round. */
export function TwoFactorCard({ onChanged }: Readonly<{ onChanged?: () => void }>) {
  const { data: view, error, reload, setData } = useApi<TwoFactorView>('/profile/two-factor');
  const [step, setStep] = useState<Step | null>(null);
  const close = () => setStep(null);

  const show = (next: TwoFactorView) => {
    setData(next);
    setStep(null);
    onChanged?.();
  };
  const turnedOn = (result: TurnedOn) => {
    setData(result.view);
    if (result.recoveryCodes) setStep({ kind: 'codes', codes: result.recoveryCodes });
    else show(result.view);
  };

  if (error) return <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>;
  if (!view) return <Skeleton variant="rounded" height={280} />;
  const on = Boolean(view.app || view.message);
  const { rule, orgs } = view.required;

  return (
    <Card>
      <CardContent>
        <Stack spacing={3}>
          <Box>
            <Stack direction="row" spacing={1.25} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="h6" component="h3">Two-step sign-in</Typography>
              <Chip size="small" variant="outlined" color={on ? 'success' : 'default'} label={on ? 'On' : 'Off'} />
            </Stack>
            <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5, maxWidth: '68ch' }}>After your password you also enter a code. Someone who knows your password still cannot get in.</Typography>
          </Box>
          {rule !== 'off' && <Alert severity="info">{orgs.join(', ')} {orgs.length === 1 ? 'asks' : 'ask'} for {rule === 'app' ? 'an authenticator app' : 'two-step sign-in'}.</Alert>}

          <Way
            title="Authenticator app" state={view.app ? `On since ${formatDate(view.app.since)}` : 'Works without a signal. Most safe.'}
            actions={<>
              <Button variant={view.app ? 'outlined' : 'contained'} onClick={() => setStep({ kind: 'app' })}>{view.app ? 'Move to a new phone' : 'Set up'}</Button>
              {view.app && <Button color="error" onClick={() => setStep({ kind: 'app-off' })}>Turn off</Button>}
            </>}
          />
          <Way
            title="Code by message" state={view.message ? `Codes go to ${view.message.to}` : 'We send a code each time you sign in.'}
            actions={<>
              {view.channels.filter((c) => c.ready && c.to && c.id !== view.message?.channel).map((c) => (
                <Button key={c.id} variant="outlined" onClick={() => setStep({ kind: 'message', channel: c.id })}>{c.id === 'email' ? 'Use my email' : 'Use my phone'}</Button>
              ))}
              {view.message && <Button color="error" onClick={() => setStep({ kind: 'message-off' })}>Turn off</Button>}
            </>}
          />
          {on && (
            <Way
              title="Recovery codes" state={view.recoveryLeft > 0 ? `${view.recoveryLeft} of 10 left, for when you do not have your phone` : 'None left. Make new ones now.'}
              actions={<Button variant="outlined" onClick={() => setStep({ kind: 'recovery' })}>Make new codes</Button>}
            />
          )}
        </Stack>
      </CardContent>

      {step?.kind === 'app' && (
        <ConfirmDialog title="Set up your authenticator app" action="Continue" onClose={close} onConfirm={async (proof) => setStep({ kind: 'scan', ...(await post<{ secret: string; uri: string }>('app', proof)) })} />
      )}
      {step?.kind === 'scan' && <ScanDialog secret={step.secret} uri={step.uri} onClose={close} onDone={turnedOn} />}
      {step?.kind === 'message' && (
        <ConfirmDialog
          title={step.channel === 'email' ? 'Send codes to your email' : 'Send codes to your phone'} action="Send a code" onClose={close}
          onConfirm={async (proof) => setStep({ kind: 'code', ...(await post<{ challenge: string; sentTo: string }>('message', { ...proof, channel: step.channel })) })}
        />
      )}
      {step?.kind === 'code' && <CodeDialog challenge={step.challenge} sentTo={step.sentTo} onClose={close} onDone={turnedOn} />}
      {(step?.kind === 'app-off' || step?.kind === 'message-off') && (
        <ConfirmDialog
          title={step.kind === 'app-off' ? 'Stop using your authenticator app?' : 'Stop sending codes?'} action="Turn off" danger onClose={close}
          text={view.app && view.message ? 'The other way stays on.' : 'Your password alone will be enough to sign in.'}
          onConfirm={async (proof) => show(await post<TwoFactorView>(step.kind === 'app-off' ? 'app/off' : 'message/off', proof))}
        />
      )}
      {step?.kind === 'recovery' && (
        <ConfirmDialog title="Make new recovery codes" text="Your old codes stop working." action="Make new codes" onClose={close} onConfirm={async (proof) => turnedOn(await post<TurnedOn>('recovery', proof))} />
      )}
      {step?.kind === 'codes' && <RecoveryCodes codes={step.codes} onClose={() => { setStep(null); onChanged?.(); }} />}
    </Card>
  );
}

function Way({ title, state, actions }: Readonly<{ title: string; state: string; actions: ReactNode }>) {
  return (
    <Box sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 2, borderTop: 1, borderColor: 'divider', pt: 2.5 }}>
      <Box sx={{ flex: '1 1 220px', minWidth: 0 }}>
        <Typography component="h4" sx={{ fontWeight: 600 }}>{title}</Typography>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{state}</Typography>
      </Box>
      <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 1 }}>{actions}</Box>
    </Box>
  );
}

const codeProps = { htmlInput: { inputMode: 'numeric', maxLength: 7 } } as const;

function ScanDialog({ secret, uri, onClose, onDone }: Readonly<{ secret: string; uri: string; onClose: () => void; onDone: (result: TurnedOn) => void }>) {
  const form = useAccountForm(confirmAppForm, { code: '' }, async (values) => onDone(await post<TurnedOn>('app/confirm', values)));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="xs" aria-labelledby="scan-title">
      <DialogTitle id="scan-title">Scan this with your app</DialogTitle>
      <form onSubmit={form.onSubmit} noValidate>
        <DialogContent sx={{ pt: 0 }}>
          <Stack spacing={2.5}>
            <Typography variant="body2" color="text.secondary">Google Authenticator, Microsoft Authenticator, 1Password and others all work.</Typography>
            <QrPicture text={uri} />
            <Box>
              <Typography variant="body2" color="text.secondary">Cannot scan? Type this key:</Typography>
              <Typography sx={{ fontFamily: monoFont, overflowWrap: 'anywhere' }}>{(secret.match(/.{1,4}/g) ?? []).join(' ')}</Typography>
            </Box>
            <TextField label="Code from the app" autoComplete="one-time-code" slotProps={codeProps} {...form.field('code', 'The 6 digits it shows now')} />
            <FormError>{form.problem}</FormError>
          </Stack>
        </DialogContent>
        <DialogActions sx={{ px: 3, pb: 2.5 }}>
          <Button onClick={onClose} disabled={form.busy}>Cancel</Button>
          <Button type="submit" variant="contained" disabled={form.busy}>{form.busy ? 'Checking…' : 'Turn on'}</Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}

function CodeDialog({ challenge, sentTo, onClose, onDone }: Readonly<{ challenge: string; sentTo: string; onClose: () => void; onDone: (result: TurnedOn) => void }>) {
  const form = useAccountForm(confirmMessageForm, { challenge, code: '' }, async (values) => onDone(await post<TurnedOn>('message/confirm', values)));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="xs" aria-labelledby="code-title">
      <DialogTitle id="code-title">Enter the code</DialogTitle>
      <form onSubmit={form.onSubmit} noValidate>
        <DialogContent sx={{ pt: 0 }}>
          <Stack spacing={2.5}>
            <Typography variant="body2" color="text.secondary">We sent it to {sentTo}.</Typography>
            <TextField label="6-digit code" autoComplete="one-time-code" slotProps={codeProps} {...form.field('code')} />
            <FormError>{form.problem}</FormError>
          </Stack>
        </DialogContent>
        <DialogActions sx={{ px: 3, pb: 2.5 }}>
          <Button onClick={onClose} disabled={form.busy}>Cancel</Button>
          <Button type="submit" variant="contained" disabled={form.busy}>{form.busy ? 'Checking…' : 'Turn on'}</Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}
