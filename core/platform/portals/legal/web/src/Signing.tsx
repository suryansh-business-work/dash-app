/**
 * Who signs a document or contract, or accepts a policy: asking people by email, what each one did and the evidence
 * of it, reminders, taking someone off, stopping, and sending the signed copy on.
 */
import {
  Card, errorMessage, fileUrl, type FileValue, formatDate, formatDateTime, FormDialog, FormNumber, FormRows, FormSwitch, FormText, KeyValues, notifySuccess, type PortalRecord, recordApi, request, StatusChip, uploadFile, useApi, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, isSigned, num, str, type Person, type Signable, type Standing } from './api.ts';
import { Confirm, Empty, FilePick, Loading, Problem, Row, toneOf, useLabel, useManager } from './common.tsx';
import { askSchema, shareSchema } from './schemas.ts';

const people = (n: number) => `${n} ${n === 1 ? 'person' : 'people'}`;
const when = (value: unknown) => (str(value) ? formatDateTime(str(value)) : '—');
const day = (value: unknown) => formatDate(str(value).slice(0, 10));

type Target = Readonly<{ module: Signable; record: PortalRecord; onClose: () => void }>;

/** The record as it is now; the one already here when it cannot be read. */
export const fresh = (org: string, module: string, record: PortalRecord): Promise<PortalRecord> =>
  request<PortalRecord>(recordApi(org, module, record.id)).catch(() => record);

const nobody = (): Person => ({ name: '', email: '', designation: '' });

/** Asks people to sign (a name and a role each), or to accept a policy (addresses, or everyone here). */
export function AskDialog({ module, record, expiryDays, onClose, onAsked }: Target & Readonly<{ expiryDays: number; onAsked: (record: PortalRecord) => void }>) {
  const { org } = usePortal();
  const policy = module === 'policies';
  const form = useSchemaForm(askSchema(policy), {
    defaultValues: { people: policy ? '' : [nobody()], everyone: false, message: '', expiresInDays: String(expiryDays), readOnly: false },
    onSubmit: async (values) => {
      const sent = await api.ask(org.slug, module, record.id, { ...values, expiresInDays: values.readOnly ? null : values.expiresInDays });
      notifySuccess(`${values.readOnly ? 'Sent to' : 'Asked'} ${people(sent.asked)}.${sent.skipped ? ` ${people(sent.skipped)} had ${values.readOnly ? 'it' : 'accepted or been asked'} already.` : ''}`);
      onAsked(sent.record);
    },
  });
  return (
    <FormDialog
      title={policy ? 'Ask people to accept' : 'Ask for signatures'}
      description={policy
        ? `Each person gets an email with a link of their own to read and accept “${str(record.values.title)}”. Whoever accepted this wording is left out.`
        : 'Each person gets an email with a link of their own to read and sign. The wording cannot change until they signed or you stop signing.'}
      submitLabel="Send"
      busyLabel="Sending…"
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      {policy ? (
        <>
          <FormSwitch name="everyone" label={`Everyone in ${org.name}`} />
          <FormText name="people" label="Email addresses" multiline minRows={3} hint="One on each line. They do not need an account." />
        </>
      ) : (
        <FormRows<Person> name="people" label="Signer" newRow={nobody} min={1} max={10} addLabel="Add a signer">
          {(nameOf) => (
            <Row>
              <FormText name={nameOf('name')} label="Name" />
              <FormText name={nameOf('email')} label="Email" type="email" />
              <FormText name={nameOf('designation')} label="Signs as" placeholder="Director" />
            </Row>
          )}
        </FormRows>
      )}
      {!policy && <FormSwitch name="readOnly" label="Only to read: nobody signs, and you can take it back" />}
      <MoreFields title={t('More options')}>
        <Stack spacing={2}>
          <FormText name="message" label="Message" multiline minRows={2} hint="A few words for the email (optional)." />
          <FormNumber name="expiresInDays" label="Days to answer" sx={{ maxWidth: 200 }} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

/** Emails the signed record, with its PDF, to anyone. */
export function ShareDialog({ module, record, onClose }: Target) {
  const { org } = usePortal();
  const form = useSchemaForm(shareSchema, {
    defaultValues: { to: '', message: '' },
    onSubmit: async (values) => {
      const { sent } = await api.share(org.slug, module, record.id, values);
      notifySuccess(`Sent to ${people(sent)}.`);
      onClose();
    },
  });
  return (
    <FormDialog
      title="Send the signed copy"
      description="They get the PDF with every signature, and a link to read it that works for a year."
      submitLabel="Send"
      busyLabel="Sending…"
      onClose={onClose}
      form={form}
    >
      <FormText name="to" label="Email addresses" multiline minRows={2} hint="Up to 10, one on each line." />
      <FormText name="message" label="Message" multiline minRows={2} />
    </FormDialog>
  );
}

/** When, how and from where somebody answered. */
export function Evidence({ request: r }: Readonly<{ request: PortalRecord }>) {
  const method = useLabel('signature-requests', 'method');
  const v = r.values;
  return (
    <KeyValues
      items={[
        ['Asked', `${when(v.sentAt)} by ${r.createdBy}`],
        ['First opened', when(v.openedAt)],
        ['Answered', when(v.closedAt)],
        ['Signed as', str(v.signedName)],
        ['How', method(v.method)],
        ['Address it came from', str(v.ip)],
        ['Browser', str(v.userAgent)],
        ['Wording fingerprint', str(v.wordingHash)],
        ['Reminders', String(num(v.reminders) ?? 0)],
        ['Answer by', when(v.expiresAt)],
      ]}
    />
  );
}

export const WAITING = ['sent', 'opened'];
/** Handed over only to read. */
const TO_READ = 'to-read';

/** Reminds the person of a request or takes them off it. */
export function RequestActions({ request: r, onChanged }: Readonly<{ request: PortalRecord; onChanged: () => void }>) {
  const { org } = usePortal();
  const [cancelling, setCancelling] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const status = str(r.values.status);
  const who = str(r.values.signerEmail);
  const toRead = status === TO_READ;
  if (status === 'signed' || status === 'cancelled') return null;
  const remind = async () => {
    setProblem(null);
    try {
      await api.remind(org.slug, r.id);
      notifySuccess(`Reminded ${who}.`);
      onChanged();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  return (
    <Box>
      {status !== 'declined' && !toRead && <Button color="inherit" onClick={() => void remind()} aria-label={`Remind ${who}`}>Remind</Button>}
      <Button color="inherit" onClick={() => setCancelling(true)} aria-label={`${toRead ? 'Take back from' : 'Take off'} ${who}`}>{toRead ? 'Take back' : 'Take off'}</Button>
      {problem && <Alert severity="error">{problem}</Alert>}
      {cancelling && (
        <Confirm
          title={toRead ? 'Take it back?' : 'Take this person off?'} confirmLabel={toRead ? 'Take back' : 'Take off'} danger onClose={() => setCancelling(false)}
          onConfirm={async () => {
            await api.cancel(org.slug, r.id);
            setCancelling(false);
            onChanged();
          }}
        >
          {toRead ? `${who} can no longer read it.` : `${who} can no longer answer. When everyone else has signed, that completes it.`}
        </Confirm>
      )}
    </Box>
  );
}

function RequestRow({ request: r, onChanged }: Readonly<{ request: PortalRecord; onChanged: () => void }>) {
  const label = useLabel('signature-requests', 'status');
  const { status, signerName, signerEmail, designation, declineReason, closedAt, expiresAt } = r.values;
  const waiting = WAITING.includes(str(status));
  return (
    <Box component="li" sx={{ py: 1.5, borderTop: 1, borderColor: 'divider' }}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Box sx={{ flexGrow: 1, minWidth: 200 }}>
          <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{str(signerName) || str(signerEmail)}</Typography>
          <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
            {[str(signerName) && str(signerEmail), str(designation), waiting ? `answer by ${day(expiresAt)}` : str(closedAt) && formatDateTime(str(closedAt))].filter(Boolean).join(' · ')}
          </Typography>
        </Box>
        <StatusChip label={label(status)} tone={waiting ? 'warn' : toneOf('status', str(status))} />
        <RequestActions request={r} onChanged={onChanged} />
      </Stack>
      {str(declineReason) && <Typography variant="body2" sx={{ mt: 1 }}>Why: {str(declineReason)}</Typography>}
      <Box component="details" sx={{ mt: 1, '& > summary': { cursor: 'pointer', py: 0.5 } }}>
        <Typography component="summary" variant="body2" color="text.secondary">Evidence</Typography>
        <Box sx={{ pt: 1 }}><Evidence request={r} /></Box>
      </Box>
    </Box>
  );
}

/** The signing of one record. `onChanged` gets the record when signing changed it. */
export function SigningCard({ module, record, onChanged }: Readonly<{ module: Signable; record: PortalRecord; onChanged: (record: PortalRecord) => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const standing = useApi<Standing>(`${api.standing(org.slug, module, record.id)}?v=${record.version}`);
  const [dialog, setDialog] = useState<'ask' | 'share' | 'stop' | null>(null);
  const policy = module === 'policies';
  const signed = isSigned(record);
  const { reload } = standing;
  const changed = (next: PortalRecord) => { setDialog(null); onChanged(next); reload(); };
  const refresh = async () => changed(await fresh(org.slug, module, record));
  const s = standing.data;
  const asked = new Set(s?.requests.filter((r) => str(r.values.status) !== TO_READ).map((r) => str(r.values.signerEmail).toLowerCase()));
  const own = s?.signatories.filter((x) => !asked.has(x.email.toLowerCase())) ?? [];
  const open = s?.signatories.some((x) => !x.signedAt) ?? false;
  const mayAsk = !signed && (!policy || manager);

  return (
    <Card
      title={policy ? 'Asked to accept' : 'Signatures'}
      action={(
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', justifyContent: 'flex-end' }}>
          {!policy && manager && open && <Button color="inherit" onClick={() => setDialog('stop')}>Stop signing</Button>}
          {signed && <Button color="inherit" onClick={() => setDialog('share')}>Send the copy</Button>}
          {mayAsk && <Button color="inherit" variant="outlined" onClick={() => setDialog('ask')}>{policy ? 'Ask people' : 'Ask to sign'}</Button>}
        </Stack>
      )}
    >
      {standing.loading && !s && <Loading />}
      {standing.error && <Problem error={standing.error} retry={reload} />}
      {s && own.length + s.requests.length === 0 && <Empty>{policy ? 'Nobody was asked by email yet.' : 'Nobody has signed or been asked yet.'}</Empty>}
      <Stack component="ul" sx={{ listStyle: 'none', m: 0, p: 0 }}>
        {own.map((x) => (
          <Box component="li" key={x.email} sx={{ py: 1.5, borderTop: 1, borderColor: 'divider' }}>
            <Typography variant="body2">{x.fullName} ({x.designation}, {x.initials}) — {x.signedAt ? `signed here ${formatDateTime(x.signedAt)}` : 'not signed yet'}</Typography>
          </Box>
        ))}
        {s?.requests.map((r) => <RequestRow key={r.id} request={r} onChanged={() => void refresh()} />)}
      </Stack>
      {dialog === 'ask' && <AskDialog module={module} record={record} expiryDays={s?.expiryDays ?? 30} onClose={() => setDialog(null)} onAsked={changed} />}
      {dialog === 'share' && <ShareDialog module={module} record={record} onClose={() => setDialog(null)} />}
      {dialog === 'stop' && (
        <Confirm
          title="Stop signing?" confirmLabel="Stop signing" danger onClose={() => setDialog(null)}
          onConfirm={async () => changed(await api.stopSigning(org.slug, module, record.id))}
        >
          Nobody can sign any more and the signatures so far are dropped. The wording can then be edited and sent again.
        </Confirm>
      )}
    </Card>
  );
}

const FILE_TYPES = '.pdf,.doc,.docx,image/*';

/** The file people sign when the wording lives in one: attached, replaced or taken off until somebody is asked. */
export function AttachmentLine({ module, record, locked, onChanged }: Readonly<{ module: Signable; record: PortalRecord; locked: boolean; onChanged: (record: PortalRecord) => void }>) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const file = record.values.attachment as FileValue | null | undefined;
  const save = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setProblem(null);
    try {
      onChanged(await api.attach(org.slug, module, record, await work()));
    } catch (e) {
      setProblem(errorMessage(e));
    }
    setBusy(false);
  };
  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="subtitle2">File</Typography>
        {file ? <Link href={fileUrl(org.slug, file.id)} target="_blank" rel="noreferrer" variant="body2" sx={{ overflowWrap: 'anywhere' }}>{file.name}</Link> : <Typography variant="body2" color="text.secondary">None attached</Typography>}
        {!locked && (
          <FilePick
            label={file ? 'Replace' : 'Attach a file'} name="File to sign" accept={FILE_TYPES} disabled={busy}
            onPick={(picked) => void save(async () => (await uploadFile(org.slug, picked, { module, field: 'attachment' })).id)}
          />
        )}
        {!locked && file && <Button color="inherit" disabled={busy} onClick={() => void save(() => Promise.resolve(null))}>Take it off</Button>}
      </Stack>
      {problem && <Alert severity="error">{problem}</Alert>}
    </Stack>
  );
}
