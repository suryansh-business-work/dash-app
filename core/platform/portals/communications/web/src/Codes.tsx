/** One-time codes: sending one, how codes work for the organization (a page, and a dialog beside the log), and what became of one. */
import {
  canManage, FormDialog, formatDateTime, FormSelect, FormText, KeyValues, Loading, notifySuccess, Problem, SectionHeader, useApi, usePortal, useSchemaForm, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str } from './api.ts';
import { count } from './common.tsx';
import { codeRulesPath, saveCodeRules, sendCode, type CodeRules } from './deskApi.ts';
import { CODE_LIMITS, codeRulesSchema, sendCodeSchema } from './schemas.ts';

const CHANNELS = [{ value: 'sms', label: 'SMS' }, { value: 'whatsapp', label: 'WhatsApp' }, { value: 'email', label: 'Email' }, { value: 'voice', label: 'Phone call' }];

function SendDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(sendCodeSchema, {
    defaultValues: { channel: 'sms', identifier: '', purpose: '' },
    onSubmit: async (values) => {
      await sendCode(org.slug, values);
      notifySuccess('The code is on its way. The log says when it is typed.');
      onDone();
    },
  });
  const channel = form.watch('channel');
  return (
    <FormDialog
      title="Send a code" submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}
      description="Proves that a number or address belongs to a person. They type the code on a page of their own; nobody here sees it."
    >
      <FormSelect name="channel" label="How" options={CHANNELS} hint={channel === 'voice' ? 'Only an MSG91 connection reads codes out.' : undefined} />
      <FormText name="identifier" label={channel === 'email' ? 'Email address' : 'Phone number'} required hint={channel === 'email' ? undefined : 'With its country code, for example +44 7946 095800'} />
      <FormText name="purpose" label="What it is for" hint="The person reads this above the code, for example Confirm your booking" />
    </FormDialog>
  );
}

const FIELDS: Array<[keyof typeof CODE_LIMITS, string, string]> = [
  ['length', 'Digits of a code', 'More digits are harder to guess.'],
  ['minutes', 'Minutes it works', ''],
  ['tries', 'Wrong codes taken', 'After that it stops working.'],
  ['wait', 'Seconds before another code', ''],
  ['resends', 'Times it may be sent again', ''],
  ['perHour', 'Codes per person an hour', ''],
];

function RulesForm({ saved, onClose }: Readonly<{ saved: CodeRules; onClose: () => void }>) {
  const { org } = usePortal();
  const r = saved.rules;
  const form = useSchemaForm(codeRulesSchema, {
    defaultValues: { ...(Object.fromEntries(FIELDS.map(([k]) => [k, String(r[k])])) as Record<keyof typeof CODE_LIMITS, string>), template: r.template, templateLanguage: r.templateLanguage },
    onSubmit: async (rules) => {
      await saveCodeRules(org.slug, { version: saved.version, rules });
      notifySuccess('Saved. Codes sent from now on follow these rules.');
      onClose();
    },
  });
  return (
    <FormDialog title="Code rules" form={form} onClose={onClose} description={saved.updatedAt ? `Changed ${formatDateTime(saved.updatedAt)} by ${saved.updatedBy}.` : 'These are the usual ones; nobody changed them yet.'}>
      {FIELDS.map(([k, label, hint]) => (
        <FormText key={k} name={k} label={label} hint={[hint, `From ${CODE_LIMITS[k][0]} to ${CODE_LIMITS[k][1]}.`].filter(Boolean).join(' ')} slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
      ))}
      <MoreFields title={t('WhatsApp template')}>
        <Stack spacing={2.5}>
          <FormText name="template" label="WhatsApp template" hint="The approved sign-in template whose first value is the code. WhatsApp takes codes no other way." />
          <FormText name="templateLanguage" label="Template language" hint="For example en or en_US" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function RulesDialog({ onClose }: Readonly<{ onClose: () => void }>) {
  const { org } = usePortal();
  const { data, error, reload } = useApi<CodeRules>(codeRulesPath(org.slug));
  if (error) return <Problem error={error} retry={reload} />;
  return data ? <RulesForm saved={data} onClose={onClose} /> : <Loading />;
}

/** How codes work here, for everyone to read; those who manage the organization change it. */
export function CodeRulesPage({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const { data, error, reload } = useApi<CodeRules>(codeRulesPath(org.slug));
  const [open, setOpen] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="How one-time codes work, for every portal that asks for one."
        actions={data && canManage(session, org) && <Button variant="contained" onClick={() => setOpen(true)}>Change the rules</Button>}
      />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && (
        <KeyValues items={[...FIELDS.map(([k, label]): [string, string] => [label, String(data.rules[k])]), ['WhatsApp template', data.rules.template || 'None: codes do not go out on WhatsApp']]} />
      )}
      {open && data && <RulesForm saved={data} onClose={() => { setOpen(false); reload(); }} />}
    </Stack>
  );
}

/** "Send a code" for everyone, "Code rules" for those who manage the organization. */
export function CodeActions({ onSent }: Readonly<{ onSent: () => void }>) {
  const { org, session } = usePortal();
  const [open, setOpen] = useState<'send' | 'rules' | null>(null);
  const close = () => setOpen(null);
  return (
    <>
      {canManage(session, org) && <Button onClick={() => setOpen('rules')}>Code rules</Button>}
      <Button variant="contained" onClick={() => setOpen('send')}>Send a code</Button>
      {open === 'send' && <SendDialog onClose={close} onDone={() => { close(); onSent(); }} />}
      {open === 'rules' && <RulesDialog onClose={close} />}
    </>
  );
}

const WAYS: Array<[string, string]> = [['smsCount', 'by SMS'], ['whatsappCount', 'on WhatsApp'], ['emailCount', 'by email'], ['voiceCount', 'by phone call']];

/** What became of one code, in words. */
export function CodeDetail({ record: { values: v } }: Readonly<{ record: PortalRecord }>) {
  const at = (key: string) => formatDateTime(str(v[key]));
  const went = WAYS.filter(([k]) => Number(v[k]) > 0).map(([k, way]) => `${count(Number(v[k]))} ${way}`).join(', ');
  const says: Record<string, ['success' | 'info' | 'warning' | 'error', string]> = {
    queued: ['info', 'Waiting to be sent.'],
    sent: ['info', 'Sent. Waiting for the person to type it.'],
    verified: ['success', `The person typed the right code${v.verifiedAt ? ` at ${at('verifiedAt')}` : ''}.`],
    failed: ['error', str(v.error) || 'The code could not be sent.'],
    expired: ['warning', str(v.error) || 'Nobody typed it in time.'],
  };
  const [severity, text] = says[str(v.status)]!;
  return (
    <Stack spacing={1.5}>
      <Alert severity={severity}>{text}</Alert>
      <KeyValues items={[['Asked for by', str(v.requestedBy) || '—'], ['Codes sent', went || 'None'], ['Codes typed', count(Number(v.verifyAttempts ?? 0))]]} />
      {v.status === 'sent' && str(v.page) && (
        <>
          <Button href={str(v.page)} target="_blank" rel="noopener noreferrer" variant="outlined" sx={{ alignSelf: 'flex-start' }}>Open the page for the code</Button>
          <Typography variant="caption" color="text.secondary">Give it to the person when they lost it. Wrong codes typed there count.</Typography>
        </>
      )}
    </Stack>
  );
}
