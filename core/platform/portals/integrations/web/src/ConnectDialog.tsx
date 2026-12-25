import { ApiError, FormCheckboxes, FormSelect, FormSwitch, FormText, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import ContentCopyIcon from '@mui/icons-material/ContentCopy';
import OpenInNewIcon from '@mui/icons-material/OpenInNew';
import { Box, IconButton, Link, Stack, TextField, Tooltip, Typography } from '@mui/material';
import { useState } from 'react';
import catalog from '../../../../catalog/apps.json';
import { createConnection, updateConnection } from './api.ts';
import { ProviderIcon } from './ProviderIcon.tsx';
import { connectionSchema } from './schemas.ts';
import { CodeField, isStepUp } from './StepUpCode.tsx';
import { StayDialog } from './StayDialog.tsx';
import type { Connection, Provider, ProviderField, Slot } from './types.ts';

/** Portals that can send through a connection (every catalog portal but this one). */
const PORTALS = catalog.apps.filter((app) => app.id !== 'integrations').map((app) => ({ value: app.id, label: app.name }));

type Props = Readonly<{
  org: string;
  provider: Provider;
  /** The slot it fills: its default is the one connection the portals use there. */
  slot: Slot | undefined;
  redirectUri: string;
  /** The connection being edited; absent to add one. */
  connection?: Connection;
  onClose: () => void;
  /** Called with the saved connection. */
  onSaved: (connection: Connection) => void;
}>;

function initialValues(provider: Provider, connection?: Connection): Record<string, string> {
  const values: Record<string, string> = {};
  for (const field of provider.fields) {
    values[field.key] = field.secret ? '' : (connection?.config[field.key] ?? field.default ?? '');
  }
  return values;
}

/** The keyboard a field opens on phones. "Name <address>" is not a plain email input. */
const INPUT_TYPE: Record<string, string | undefined> = { number: 'number', url: 'url', phone: 'tel' };

function FieldInput({ field, saved }: Readonly<{ field: ProviderField; saved: boolean }>) {
  const common = { name: `values.${field.key}`, label: field.label, required: field.required && !saved, hint: saved ? 'Saved. Leave blank to keep it.' : field.help };
  if (field.type === 'select') return <FormSelect {...common} options={(field.options ?? []).map((value) => ({ value, label: value }))} />;
  const placeholder = saved ? '••••••••' : field.placeholder;
  // A key file is pasted whole: one line of dots would hide that half of it is missing.
  if (field.type === 'json') return <FormText {...common} multiline minRows={3} maxRows={8} placeholder={placeholder} slotProps={{ htmlInput: { spellCheck: false, autoComplete: 'off' } }} />;
  return (
    <FormText
      {...common} type={field.secret ? 'password' : (INPUT_TYPE[field.type ?? ''] ?? 'text')} placeholder={placeholder} autoComplete={field.secret ? 'new-password' : 'off'}
      slotProps={{ htmlInput: { spellCheck: false } }}
    />
  );
}

const OWN = new Set(['name', 'portals', 'notes']);

/** The server names a provider's field by its key alone; here it is one of the `values`. */
function inPlace(err: unknown): unknown {
  if (!(err instanceof ApiError)) return err;
  const fields = Object.fromEntries(Object.entries(err.fields).map(([key, message]) => [OWN.has(key) ? key : `values.${key}`, message]));
  return new ApiError(err.status, err.status === 409 ? 'Someone else changed this connection. Close and open it again.' : err.message, fields);
}

/** Adds or edits a connection: the provider's own fields, which portals may use it and whether it is the default. */
export function ConnectDialog({ org, provider, slot, redirectUri, connection, onClose, onSaved }: Props) {
  const kept = connection?.secretKeys ?? [];
  const [asking, setAsking] = useState(false);
  const form = useSchemaForm(connectionSchema(provider, kept), {
    defaultValues: {
      name: connection?.name ?? provider.name, values: initialValues(provider, connection), portals: connection?.portals ?? [], isDefault: connection?.isDefault ?? false, notes: connection?.notes ?? '', code: '',
    },
    onSubmit: async ({ values, ...rest }) => {
      // Blank secrets are left out, so the server keeps the saved ones.
      const sent = Object.fromEntries(provider.fields.filter((f) => !f.secret || values[f.key] !== '').map((f) => [f.key, values[f.key] as string]));
      const body = { provider: provider.id, ...rest, values: sent, version: connection?.version };
      try {
        onSaved(await (connection ? updateConnection(org, connection.id, body) : createConnection(org, body)));
      } catch (err) {
        if (isStepUp(err)) setAsking(true);
        throw inPlace(err);
      }
    },
  });
  const ticked = form.watch('portals').length;
  const label = provider.auth === 'oauth' ? 'Save and authorize' : 'Connect';
  const input = (field: ProviderField) => <FieldInput key={field.key} field={field} saved={kept.includes(field.key)} />;
  const optional = provider.fields.filter((field) => !field.required);
  return (
    <StayDialog form={form} title={<Title provider={provider} connection={connection} />} submitLabel={connection ? 'Save' : label} busyLabel="Saving…" closeLabel="Cancel" maxWidth="sm" onClose={onClose}>
      <Setup provider={provider} />
      {provider.auth === 'oauth' && <RedirectUri value={redirectUri} />}
      <FormText name="name" label="Connection name" required hint={'Shown to people choosing how to send, e.g. "Sales WhatsApp".'} />
      {provider.fields.filter((field) => field.required).map(input)}
      {asking && <CodeField org={org} />}
      {optional.length > 0 && (
        <MoreFields title={t('Advanced options')}>
          <Stack spacing={2}>{optional.map(input)}</Stack>
        </MoreFields>
      )}
      <MoreFields title={t('Where it is used')}>
        <Stack spacing={2}>
          <FormSwitch name="isDefault" label={`Default for ${slot?.name ?? 'this slot'}`} hint="The one portals use, unless another is kept for them below; the slot's current default stops being it." />
          <FormCheckboxes
            name="portals" label="Keep it for some portals" options={PORTALS}
            hint={ticked === 0 ? 'None ticked: every portal may use it, when it is the default.' : `The ${ticked} ticked send through it instead of the default; the others never do.`}
          />
        </Stack>
      </MoreFields>
      <MoreFields title={t('For your team')}>
        <FormText name="notes" label="Notes" multiline minRows={2} hint="For your team: who owns the account, when the key is changed. Never put a key here." />
      </MoreFields>
    </StayDialog>
  );
}

function Title({ provider, connection }: Readonly<{ provider: Provider; connection?: Connection }>) {
  return (
    <Box sx={{ display: 'flex', alignItems: 'center', gap: 1.25 }}>
      <ProviderIcon provider={provider} size={32} />
      <Box sx={{ minWidth: 0 }}>
        <Typography variant="h2" component="h2">{connection ? `Edit ${connection.name}` : `Connect ${provider.name}`}</Typography>
        <Typography variant="body2" color="text.secondary">{provider.summary}</Typography>
      </Box>
    </Box>
  );
}

function Setup({ provider: { setup = [], docs } }: Readonly<{ provider: Provider }>) {
  if (setup.length === 0) return null;
  return (
    <Box sx={{ bgcolor: 'action.hover', borderRadius: 1, px: 1.5, py: 1 }}>
      <Stack direction="row" sx={{ alignItems: 'center', justifyContent: 'space-between', mb: 0.5 }}>
        <Typography variant="subtitle2">Before you start</Typography>
        <Link href={docs} target="_blank" rel="noopener noreferrer" variant="body2" sx={{ display: 'inline-flex', alignItems: 'center', gap: 0.25 }}>
          Developer docs <OpenInNewIcon sx={{ fontSize: 14 }} />
        </Link>
      </Stack>
      <Box component="ol" sx={{ m: 0, pl: 2.5, typography: 'body2', color: 'text.secondary', '& li + li': { mt: 0.25 } }}>
        {setup.map((step) => <li key={step}>{step}</li>)}
      </Box>
    </Box>
  );
}

/** The address the provider sends people back to, to copy into its app. */
function RedirectUri({ value }: Readonly<{ value: string }>) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(value);
    setCopied(true);
  };
  const button = (
    <Tooltip title={copied ? 'Copied' : 'Copy'}>
      <IconButton size="small" onClick={() => void copy()} aria-label="Copy the redirect URI"><ContentCopyIcon fontSize="inherit" /></IconButton>
    </Tooltip>
  );
  return <TextField label="Redirect URI (add it to the provider's app)" value={value} slotProps={{ htmlInput: { readOnly: true }, input: { endAdornment: button } }} fullWidth />;
}
