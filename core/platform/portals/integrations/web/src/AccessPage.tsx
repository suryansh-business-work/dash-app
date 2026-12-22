import { FormDialog, SectionHeader, errorMessage, notifySuccess, useApi, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import { Alert, Box, Card, CircularProgress, MenuItem, Stack, Switch, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { accessPath, setManagers, setStepUp } from './api.ts';
import { codeOnlySchema } from './schemas.ts';
import { CodeField } from './StepUpCode.tsx';
import type { Access, Registry } from './types.ts';

/** Turning the rule on or off needs a code, which proves that codes reach the person before everybody depends on them. */
function StepUpDialog({ org, on, onClose, onDone }: Readonly<{ org: string; on: boolean; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(codeOnlySchema, {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => {
      await setStepUp(org, on, code);
      notifySuccess(on ? 'Keys now ask for an emailed code.' : 'Keys no longer ask for a code.');
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={on ? 'Ask for a code' : 'Stop asking for a code'} submitLabel={on ? 'Turn on' : 'Turn off'} busyLabel="Saving…" maxWidth="xs" onClose={onClose}>
      <CodeField org={org} />
    </FormDialog>
  );
}

/** Who may change which kind of connection, and whether changing or downloading keys asks for an emailed code. */
export function AccessPage({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const registry = useApi<Registry>('/api/integrations/providers');
  const access = useApi<Access>(accessPath(org.slug));
  const [asking, setAsking] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);

  const error = registry.error ?? access.error;
  if (error) return <Alert severity="error">{errorMessage(error)}</Alert>;
  if (!registry.data || !access.data) {
    return (
      <Box sx={{ display: 'grid', placeItems: 'center', py: 6 }}>
        <CircularProgress size={24} aria-label="Loading" />
      </Box>
    );
  }
  const data = access.data;
  const names = new Map(registry.data.groups.map((g) => [g.id, g.name]));

  async function name(group: string, label: string, emails: string[]) {
    setBusy(true);
    try {
      await setManagers(org.slug, group, emails);
      setSaid({ ok: true, text: `${label}: ${emails.length === 0 ? 'only owners and admins manage it now.' : `${emails.join(', ')} manage it.`}` });
      access.reload();
    } catch (err) {
      setSaid({ ok: false, text: errorMessage(err) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Owners and admins manage every connection. Name members to manage one kind of connection, like Domain control, and nothing else." />
      {said && (
        <Alert severity={said.ok ? 'success' : 'error'} onClose={() => setSaid(null)}>
          {said.text}
        </Alert>
      )}
      {!data.canManage ? (
        <Typography color="text.secondary">
          {data.groups.length === 0 ? 'You manage no connection. Ask an owner or admin.' : `You manage: ${data.groups.map((g) => names.get(g) ?? g).join(', ')}.`}
        </Typography>
      ) : (
        <>
          <Card variant="outlined" sx={{ p: 2 }}>
            <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between', gap: 2 }}>
              <Box>
                <Typography variant="subtitle1" component="h2">
                  Ask for a code before keys change
                </Typography>
                <Typography variant="body2" color="text.secondary">
                  New keys, and downloading or uploading them, need a code that is emailed to the person. It needs an email connection.
                </Typography>
              </Box>
              <Switch checked={data.stepUp} onChange={() => setAsking(!data.stepUp)} slotProps={{ input: { 'aria-label': 'Ask for a code before keys change' } }} />
            </Stack>
          </Card>
          <Typography variant="subtitle1" component="h2">
            Managers by kind of connection
          </Typography>
          <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fill, minmax(min(280px, 100%), 1fr))' }}>
            {registry.data.groups.map((g) => (
              <TextField
                key={g.id} select size="small" label={g.name} disabled={busy} helperText={g.summary}
                value={data.delegates?.[g.id] ?? []}
                onChange={(e) => void name(g.id, g.name, e.target.value as unknown as string[])}
                slotProps={{ select: { multiple: true, displayEmpty: true, renderValue: (v) => (v as string[]).join(', ') || 'Owners and admins only' } }}
              >
                {(data.members ?? []).map((m) => (
                  <MenuItem key={m.email} value={m.email}>
                    {m.email}
                  </MenuItem>
                ))}
              </TextField>
            ))}
          </Box>
          {(data.members ?? []).length === 0 && <Typography color="text.secondary">Every member is an owner or admin already: invite members to name them here.</Typography>}
        </>
      )}
      {asking !== null && (
        <StepUpDialog
          org={org.slug} on={asking} onClose={() => setAsking(null)}
          onDone={() => {
            setAsking(null);
            access.reload();
          }}
        />
      )}
    </Stack>
  );
}
