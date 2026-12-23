import { errorMessage, FormDialog, FormPassword, FormSwitch, useSchemaForm } from '@dashapp/platform-ui';
import { Alert, Box, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import { downloadJson, exportConnections, importConnections, previewImport, type ImportPreview, type ImportResult, type ImportSkipped } from './api.ts';
import { FileButton } from './FileButton.tsx';
import { exportSchema, importSchema } from './schemas.ts';
import { CodeField, isStepUp } from './StepUpCode.tsx';
import { StayDialog } from './StayDialog.tsx';
import type { Connection } from './types.ts';

const fileName = (org: string, only?: Connection) => {
  const day = new Date().toISOString().slice(0, 10);
  const what = only ? only.name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') : 'all';
  return `integrations-${org}-${what}-${day}.json`;
};

/** Downloads one connection, or all of them, as a file to upload into another organization or keep as a backup. */
export function ExportDialog({ org, only, count, onClose }: Readonly<{ org: string; only?: Connection; count: number; onClose: () => void }>) {
  const [asking, setAsking] = useState(false);
  const form = useSchemaForm(exportSchema, {
    defaultValues: { withSecrets: false, passphrase: '', again: '', code: '' },
    onSubmit: async ({ withSecrets, passphrase, code }) => {
      try {
        const file = await exportConnections(org, only ? [only.id] : [], withSecrets ? passphrase : '', code);
        downloadJson(fileName(org, only), file);
        onClose();
      } catch (err) {
        if (isStepUp(err)) setAsking(true);
        throw err;
      }
    },
  });
  return (
    <FormDialog
      form={form} title={only ? `Download ${only.name}` : `Download all ${count} connections`} submitLabel="Download" busyLabel="Preparing…" maxWidth="xs" onClose={onClose}
      description="A JSON file with the settings, which portals may use each connection, and which one is the default. Upload it here or in another organization."
    >
      <FormSwitch name="withSecrets" label="Include keys and tokens" />
      {form.watch('withSecrets') ? (
        <>
          <FormPassword name="passphrase" label="Passphrase" required hint="At least 10 characters. The keys are encrypted with it; without it the file cannot restore them." />
          <FormPassword name="again" label="Passphrase again" required />
        </>
      ) : <Alert severity="info">Without keys, each uploaded connection asks for them again before it can send.</Alert>}
      {asking && <CodeField org={org} />}
    </FormDialog>
  );
}

function summary(r: ImportResult): string {
  const parts = [`${r.created} added`, `${r.updated} updated`];
  if (r.skipped.length > 0) parts.push(`${r.skipped.length} skipped`);
  return `${parts.join(', ')}.`;
}

const SECRETS: Record<ImportResult['secrets'], string> = {
  restored: 'Keys and tokens were restored.',
  'left-out': 'The file had no keys: open each connection and enter them.',
  'passphrase-needed': 'The keys were not restored: upload again with the passphrase.',
};

function Skipped({ items }: Readonly<{ items: ImportSkipped[] }>) {
  return (
    <Box component="ul" sx={{ m: 0, mt: 0.5, pl: 2.5 }}>
      {items.map((s) => (
        <li key={`${s.provider} ${s.name} ${s.reason}`}>
          {s.name}: {s.reason}
        </li>
      ))}
    </Box>
  );
}

/** What the chosen file would add and replace. */
function Preview({ plan }: Readonly<{ plan: ImportPreview }>) {
  const groups = [
    { label: 'Will be added', items: plan.planned.filter((p) => p.action === 'add') },
    { label: 'Will be replaced', items: plan.planned.filter((p) => p.action === 'replace') },
  ].filter((g) => g.items.length > 0);
  return (
    <Stack spacing={1}>
      {groups.map((g) => (
        <Box key={g.label}>
          <Typography variant="subtitle2">
            {g.label} ({g.items.length})
          </Typography>
          <Typography variant="body2" color="text.secondary">
            {g.items.map((p) => `${p.name} (${p.providerName})`).join(', ')}
          </Typography>
        </Box>
      ))}
      {plan.planned.length === 0 && <Alert severity="warning">Nothing in this file can be uploaded.</Alert>}
      {plan.skipped.length > 0 && (
        <Alert severity="warning">
          Will be skipped:
          <Skipped items={plan.skipped} />
        </Alert>
      )}
      {plan.secrets === 'passphrase-needed' && <Alert severity="info">This file has keys: enter its passphrase to restore them too.</Alert>}
    </Stack>
  );
}

/** Uploads a downloaded file: connections with the same provider and name are updated, the rest are added. */
export function ImportDialog({ org, onClose, onDone }: Readonly<{ org: string; onClose: () => void; onDone: () => void }>) {
  const [reading, setReading] = useState(false);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [plan, setPlan] = useState<ImportPreview | null>(null);
  const [asking, setAsking] = useState(false);
  const form = useSchemaForm(importSchema, {
    defaultValues: { file: null as { name: string; data: unknown } | null, passphrase: '', code: '' },
    onSubmit: async ({ file, passphrase, code }) => {
      try {
        setResult(await importConnections(org, file.data, passphrase, code));
      } catch (err) {
        if (isStepUp(err)) setAsking(true);
        throw err;
      }
      setPlan(null);
      onDone();
    },
  });

  /** Shows what the file would do before anything is uploaded. */
  async function pick(picked: File | undefined) {
    form.clearErrors('file');
    setResult(null);
    if (!picked) return;
    setPlan(null);
    form.setValue('file', null);
    setReading(true);
    try {
      const data: unknown = JSON.parse(await picked.text());
      setPlan(await previewImport(org, data));
      form.setValue('file', { name: picked.name, data });
    } catch (err) {
      form.setError('file', { message: err instanceof SyntaxError ? `${picked.name} is not a downloaded integrations file.` : errorMessage(err) });
    } finally {
      setReading(false);
    }
  }

  return (
    <StayDialog form={form} title="Upload connections" submitLabel="Upload" busyLabel="Working…" closeLabel={result ? 'Done' : 'Cancel'} busy={reading} onClose={onClose}>
      {result && (
        <Alert severity={result.skipped.length > 0 ? 'warning' : 'success'}>
          {summary(result)} {SECRETS[result.secrets]}
          {result.skipped.length > 0 && <Skipped items={result.skipped} />}
        </Alert>
      )}
      <Typography variant="body2" color="text.secondary">
        One connection or many, from a file downloaded here. A connection with the same provider and name is updated; the others are added.
      </Typography>
      <FileButton name="file" label="Integrations file" accept="application/json,.json" onPick={(file) => void pick(file)} />
      {plan && <Preview plan={plan} />}
      <FormPassword name="passphrase" label="Passphrase" autoComplete="off" hint="The one used to download it, if the file has keys." />
      {asking && <CodeField org={org} />}
    </StayDialog>
  );
}
