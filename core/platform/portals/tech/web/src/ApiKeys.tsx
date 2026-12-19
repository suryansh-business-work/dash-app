/** API keys: what an app uses to ask for its feature flags and updates, and a build server to add releases and builds. A key shows once. */
import { Card, CodeBlock, formatDateTime, FormDialog, FormSelect, FormText, SectionHeader, StatusChip, useConfirm, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { createKey, keysPath, revokeKey, type ApiKey } from './api.ts';
import { copy, Loaded, Rows, useAct } from './common.tsx';
import { KEY_USES, keySchema } from './schemas.ts';

/** How to call what a key opens, with the address this portal is open at. */
const example = (what: string, body: object) =>
  `POST ${window.location.origin}/api/tech/v1/${what}\nAuthorization: Bearer YOUR_KEY\nContent-Type: application/json\n\n${JSON.stringify(body)}`;

export function ApiKeys({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Each key opens one thing only and belongs to this organization. Keep it on your servers; revoke it when somebody who knew it leaves." />
      <Loaded<{ items: ApiKey[]; canManage: boolean }> path={keysPath(org.slug)}>{(d, reload) => <Keys keys={d.items} canManage={d.canManage} reload={reload} />}</Loaded>
      <Card title="How to call">
        <Stack spacing={2}>
          <CodeBlock label={KEY_USES.flags!} text={example('flags', { email: 'ana@example.com', environment: 'production' })} />
          <CodeBlock label={KEY_USES['sign-ins']!} text={example('sign-ins', { email: 'ana@example.com', outcome: 'failed', method: 'location', app: 'Web shop', ip: '203.0.113.7', locationError: 'Outside the office' })} />
          <CodeBlock label={KEY_USES.releases!} text={example('releases', { release: '1.4.0', environment: 'production' })} />
          <CodeBlock label={`${KEY_USES.releases}: a build`} text={example('builds', { platform: 'android', app: 'com.example.shop', version: '1.4.0', number: 140, environment: 'production' })} />
          <CodeBlock label={KEY_USES.installs!} text={example('apps/check-in', { platform: 'android', app: 'com.example.shop', version: '1.4.0', device: 'an-id-you-make-up', os: 'Android 16' })} />
          {session.user.admin && <CodeBlock label={KEY_USES.limits!} text={example('limits/check', { channel: 'rest', surface: 'website', app: 'shop', method: 'POST', path: '/login', ip: '203.0.113.7', userId: 'ana@example.com' })} />}
        </Stack>
      </Card>
    </Stack>
  );
}

function Keys({ keys, canManage, reload }: Readonly<{ keys: ApiKey[]; canManage: boolean; reload: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const { act } = useAct();
  const [adding, setAdding] = useState(false);
  const [fresh, setFresh] = useState('');
  const revoke = async (k: ApiKey) => {
    const sure = await confirm({ title: `Revoke ${k.name}?`, message: 'Whatever uses it stops working at once. This cannot be undone.', confirmLabel: 'Revoke', destructive: true });
    if (sure) await act(() => revokeKey(org.slug, k.id).then(reload), 'Revoked.');
  };
  const state = (k: ApiKey) => {
    if (k.revokedAt) return <StatusChip label="Revoked" />;
    return canManage ? <Button color="error" aria-label={`Revoke ${k.name}`} onClick={() => void revoke(k)}>Revoke</Button> : <StatusChip label="Works" tone="good" />;
  };
  return (
    <Card title="Keys" action={canManage && <Button variant="contained" color="inherit" onClick={() => setAdding(true)}>New key</Button>}>
      {!canManage && <Alert severity="info">Only the organization&apos;s owners and admins make and revoke keys.</Alert>}
      {fresh && (
        <Alert severity="success">
          <Stack spacing={1} sx={{ overflowWrap: 'anywhere' }}>
            <span>Copy the key now, it is not shown again:</span>
            <code>{fresh}</code>
            <Stack direction="row" spacing={1}>
              <Button color="inherit" variant="outlined" onClick={() => void act(() => copy(fresh), 'Copied.')}>Copy key</Button>
              <Button color="inherit" onClick={() => setFresh('')}>I have copied it</Button>
            </Stack>
          </Stack>
        </Alert>
      )}
      <Rows
        label="API keys" head={['Name', 'It may', 'Ends with', 'Made by', 'Last used', 'State']} empty="No key yet."
        rows={keys.map((k) => ({ key: k.id, cells: [k.name, KEY_USES[k.use], k.hint, k.createdBy, k.lastUsedAt ? formatDateTime(k.lastUsedAt) : 'Never', state(k)] }))}
      />
      {adding && <NewKey onClose={() => setAdding(false)} onDone={(key) => { setAdding(false); setFresh(key); reload(); }} />}
    </Card>
  );
}

function NewKey({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (key: string) => void }>) {
  const { org, session } = usePortal();
  // Only the platform team's servers ask the limiter.
  const uses = Object.entries(KEY_USES).filter(([use]) => use !== 'limits' || session.user.admin);
  const form = useSchemaForm(keySchema, {
    defaultValues: { name: '', use: 'flags' },
    onSubmit: async (key) => onDone((await createKey(org.slug, key)).key),
  });
  return (
    <FormDialog form={form} title="New API key" submitLabel="Make key" onClose={onClose}>
      <FormText name="name" label="What it is for" hint='Such as "Web shop" or "Build server".' />
      <FormSelect name="use" label="It may" options={uses.map(([value, label]) => ({ value, label }))} />
    </FormDialog>
  );
}
