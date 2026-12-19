import { Alert, Box, Button, Card, CardContent, Link, Skeleton, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import type { DeletionView } from '../../../server/account/deletion.ts';
import type { PrivacyView } from '../../../server/account/policy.ts';
import { api, useApi, type PublicUser } from '../../api.ts';
import { formatDate, formatDateTime } from '../../dates.tsx';
import { deletionForm } from '../../forms/account.ts';
import { ConfirmDialog } from '../account/ConfirmDialog.tsx';

type Privacy = PrivacyView & { deletion: DeletionView };

function saveFile(name: string, data: unknown): void {
  const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }));
  const link = Object.assign(document.createElement('a'), { href: url, download: name });
  link.click();
  URL.revokeObjectURL(url);
}

/** Agreements, a copy of the data, and deleting the account. */
export function PrivacyTab({ user }: Readonly<{ user: PublicUser }>) {
  const { data, error, reload, setData } = useApi<Privacy>('/profile/privacy');
  const [open, setOpen] = useState<'export' | 'delete' | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  if (error) return <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>;
  if (!data) return <Skeleton variant="rounded" height={320} />;
  const { asked, consents, deletion } = data;

  const run = async (send: () => Promise<unknown>, text: string) => {
    setMessage(null);
    try {
      await send();
      await reload();
      setMessage({ ok: true, text });
    } catch (problem) {
      setMessage({ ok: false, text: problem instanceof Error ? problem.message : 'This did not work. Try again.' });
    }
  };

  return (
    <Stack spacing={3}>
      {message && <Alert severity={message.ok ? 'success' : 'error'} role={message.ok ? 'status' : 'alert'}>{message.text}</Alert>}
      <Card>
        <CardContent>
          <Typography variant="h6" component="h3">What you agreed to</Typography>
          {asked && (
            <Alert severity="info" sx={{ my: 2 }} action={<Button onClick={() => void run(() => api('/profile/privacy/agree', { method: 'POST', body: {} }), 'Thank you. This is saved.')}>I agree</Button>}>
              The <Terms {...asked} /> changed. Read them and agree to go on.
            </Alert>
          )}
          {consents.length === 0 && !asked && <Typography variant="body2" color="text.secondary">Nothing yet. No terms are asked for here.</Typography>}
          <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
            {consents.map((consent) => (
              <Box component="li" key={`${consent.version}-${consent.at}`} sx={{ py: 1.25, borderTop: 1, borderColor: 'divider' }}>
                <Typography variant="body2"><Terms {...consent} />, version {consent.version}</Typography>
                <Typography variant="caption" color="text.secondary">{formatDateTime(consent.at)}, {consent.how === 'sign-up' ? 'when you created your account' : 'when you were asked'}</Typography>
              </Box>
            ))}
          </Stack>
        </CardContent>
      </Card>

      <Card>
        <CardContent sx={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 2 }}>
          <Box sx={{ flex: '1 1 260px', minWidth: 0 }}>
            <Typography variant="h6" component="h3">Download my data</Typography>
            <Typography variant="body2" color="text.secondary">Your account, organizations, sign-ins, devices and agreements in one JSON file. Records inside a portal stay with that organization: ask them for a copy.</Typography>
          </Box>
          <Button variant="outlined" onClick={() => setOpen('export')}>Download</Button>
        </CardContent>
      </Card>

      <Card>
        <CardContent>
          <Typography variant="h6" component="h3">Delete my account</Typography>
          {deletion.request ? (
            <Alert severity="warning" sx={{ mt: 1.5 }} action={<Button onClick={() => void run(() => api('/profile/deletion', { method: 'DELETE' }), 'Your account stays.')}>Keep my account</Button>}>
              Your account is deleted on {formatDate(deletion.request.dueAt)}. Until then you can change your mind.{deletion.request.note && ` It waits: ${deletion.request.note}`}
            </Alert>
          ) : (
            <Stack spacing={2} sx={{ alignItems: 'flex-start', mt: 0.5 }}>
              <Typography variant="body2" color="text.secondary">
                {deletion.allowed ? `It is deleted ${deletion.days} days after you ask. Until then you can change your mind.` : 'This is not switched on here. Ask your administrator.'}
              </Typography>
              {deletion.allowed && deletion.blocked && <Alert severity="info">{deletion.blocked}</Alert>}
              {deletion.allowed && !deletion.blocked && <Button variant="outlined" color="error" onClick={() => setOpen('delete')}>Delete my account…</Button>}
            </Stack>
          )}
        </CardContent>
      </Card>

      {open === 'export' && (
        <ConfirmDialog
          title="Download my data" action="Download" onClose={() => setOpen(null)}
          onConfirm={async (proof) => { saveFile('my-dashapp-data.json', await api('/profile/export', { method: 'POST', body: proof })); setOpen(null); setMessage({ ok: true, text: 'Your data was downloaded.' }); }}
        />
      )}
      {open === 'delete' && (
        <ConfirmDialog
          title="Delete your account?" action="Delete my account" danger onClose={() => setOpen(null)}
          text={`You lose access to every organization. It happens after ${deletion.days} days.`}
          extra={{
            schema: deletionForm, values: { confirmEmail: '', reason: '' },
            fields: (form) => <>
              <TextField label={`Type ${user.email}`} autoComplete="off" {...form.field('confirmEmail')} />
              <TextField label="Why are you leaving?" multiline minRows={2} {...form.field('reason', 'Optional')} />
            </>,
          }}
          onConfirm={async (values) => {
            const next = await api<DeletionView>('/profile/deletion', { method: 'POST', body: values });
            setData({ ...data, deletion: next });
            setOpen(null);
          }}
        />
      )}
    </Stack>
  );
}

export function Terms({ termsUrl, privacyUrl }: Readonly<{ termsUrl: string; privacyUrl: string }>) {
  const link = (url: string, text: string) => <Link href={url} target="_blank" rel="noreferrer">{text}</Link>;
  if (termsUrl && privacyUrl) return <>{link(termsUrl, 'terms')} and {link(privacyUrl, 'privacy policy')}</>;
  return termsUrl ? link(termsUrl, 'terms') : link(privacyUrl, 'privacy policy');
}
