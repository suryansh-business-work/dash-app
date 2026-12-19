/**
 * The code before the server's keys: when it is on, a key is revealed only after a code from an email was typed, for a
 * quarter of an hour. Switching it on or off needs a code too, so it is never on while the emails do not arrive.
 */
import { Card, formatDateTime, FormDialog, FormText, notifyError, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { askUnlockCode, unlock, unlockPath, type Unlock } from './api.ts';
import { History, Loaded, message } from './common.tsx';
import { codeSchema } from './schemas.ts';

/** What the code is for: reading keys now, or switching the lock on or off. */
type Wish = { title: string; label: string; on?: boolean };
type Asked = Wish & { ask: string; minutes: number };

export function UnlockCard({ org }: Readonly<{ org: string }>) {
  return <Card title="A code before every key"><Loaded<Unlock> path={unlockPath(org)}>{(u, reload) => <Lock org={org} now={u} reload={reload} />}</Loaded></Card>;
}

function Lock({ org, now, reload }: Readonly<{ org: string; now: Unlock; reload: () => void }>) {
  const { session } = usePortal();
  const [asked, setAsked] = useState<Asked | null>(null);
  const [busy, setBusy] = useState(false);
  const ask = async (wish: Wish) => {
    setBusy(true);
    try {
      setAsked({ ...wish, ...(await askUnlockCode(org)) });
    } catch (e) {
      notifyError(message(e));
    }
    setBusy(false);
  };
  const button = (wish: Wish) => <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void ask(wish)}>{wish.label}</Button>;
  return (
    <Stack spacing={1.5}>
      {!now.on && <Typography variant="body2">Off: a platform admin reveals a key without another question. Switch it on to ask for a code from an email first.</Typography>}
      {now.on && !now.openUntil && <Alert severity="info">Locked. A code from an email opens the keys for {now.minutes} minutes, for you only.</Alert>}
      {now.on && now.openUntil && <Alert severity="success">Open for you until {formatDateTime(now.openUntil)}.</Alert>}
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
        {now.on && !now.openUntil && button({ title: 'Unlock the keys', label: 'Send me a code' })}
        {now.on
          ? button({ title: 'Reveal keys without a code', label: 'Switch off', on: false })
          : button({ title: 'Ask for a code first', label: 'Switch on', on: true })}
      </Stack>
      {now.history.length > 0 && <History lines={now.history} empty="" />}
      {asked && <CodeDialog asked={asked} email={session.user.email} org={org} onClose={() => setAsked(null)} onDone={() => { setAsked(null); reload(); }} />}
    </Stack>
  );
}

function CodeDialog({ asked, email, org, onClose, onDone }: Readonly<{ asked: Asked; email: string; org: string; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(codeSchema, {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => {
      await unlock(org, { ask: asked.ask, code, on: asked.on });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={asked.title} description={`A code goes to ${email}. It works for ${asked.minutes} minutes.`} submitLabel="Confirm" maxWidth="xs" onClose={onClose}>
      <FormText name="code" label="Code" autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 12 } }} />
    </FormDialog>
  );
}
