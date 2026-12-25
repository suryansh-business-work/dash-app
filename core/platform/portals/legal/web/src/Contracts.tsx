/**
 * Contracts: who each one is with, its type and status, value and term, and its wording or file. A contract is
 * viewed, edited until people are asked to sign it, signed (a signed draft comes into force), sent on as a PDF,
 * archived and deleted. `?open=<id>` opens one.
 */
import {
  Card, formatDate, formatDateTime, formatMoney, FormDate, FormDialog, FormNumber, FormSwitch, FormText, KeyValues, LogView, moneyLabel, type PortalRecord, StatusChip, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, isSigned, num, str } from './api.ts';
import { Confirm, OptionField, Problem, Row, toneOf, useLabel, useModule, useOpened } from './common.tsx';
import { contractSchema } from './schemas.ts';
import { SignDialog } from './SignDialog.tsx';
import { AttachmentLine, SigningCard } from './Signing.tsx';
import { FormWording, printWording, WordingView } from './wording.tsx';

export const LOCKED = 'This contract is signed and can no longer be edited.';

export function Contracts({ title }: Readonly<{ title: string }>) {
  const module = useModule('contracts');
  const [creating, setCreating] = useState(false);
  const { opened, problem, open: setOpen } = useOpened('contracts');
  const [reloadKey, setReloadKey] = useState(0);
  const refresh = () => setReloadKey((k) => k + 1);

  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      {problem && <Problem error={problem} />}
      <LogView
        module={module}
        tabs={{ field: 'status', all: 'All contracts' }}
        filters={['type', 'signingStatus']}
        columns={['title', 'contractNo', 'counterparty', 'type', 'status', 'value', 'endDate']}
        tone={toneOf}
        reloadKey={reloadKey}
        onOpen={setOpen}
        empty="No contracts yet."
        actions={<Button variant="contained" color="inherit" onClick={() => setCreating(true)}>New contract</Button>}
      />
      {creating && (
        <ContractForm
          contract={null}
          onClose={() => setCreating(false)}
          onSaved={(c) => { setCreating(false); refresh(); setOpen(c); }}
        />
      )}
      {opened && <ContractView key={opened.id} contract={opened} onClose={() => setOpen(null)} onChanged={(c) => { refresh(); setOpen(c); }} />}
    </Stack>
  );
}

const valuesOf = (c: PortalRecord | null, owner: string) => ({
  title: str(c?.values.title),
  counterparty: str(c?.values.counterparty),
  type: str(c?.values.type) || 'other',
  status: str(c?.values.status) || 'draft',
  value: num(c?.values.value)?.toString() ?? '',
  startDate: str(c?.values.startDate),
  endDate: str(c?.values.endDate),
  autoRenews: c?.values.autoRenews === true,
  owner: c ? str(c.values.owner) : owner,
  ownerEmail: c ? str(c.values.ownerEmail) : owner,
  description: str(c?.values.description),
  content: str(c?.values.content),
  documentUrl: str(c?.values.documentUrl),
});

export function ContractForm({ contract, onClose, onSaved }: Readonly<{ contract: PortalRecord | null; onClose: () => void; onSaved: (c: PortalRecord) => void }>) {
  const { org, session } = usePortal();
  const form = useSchemaForm(contractSchema, {
    defaultValues: valuesOf(contract, session.user.email),
    onSubmit: async (values) => {
      const body = { ...values, version: contract?.version };
      onSaved(contract ? await api.editContract(org.slug, contract.id, body) : await api.createContract(org.slug, body));
    },
  });

  return (
    <FormDialog
      title={contract ? 'Edit contract' : 'New contract'}
      submitLabel={contract ? 'Save' : 'Create contract'}
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <FormText name="title" label="Title" />
      <FormText name="counterparty" label="Counterparty" hint="Who the contract is with" />
      <Row>
        <OptionField module="contracts" field="type" />
        <OptionField module="contracts" field="status" />
      </Row>
      <MoreFields title={t('Value and dates')} defaultExpanded={Boolean(contract?.values.value || contract?.values.startDate || contract?.values.endDate)}>
        <Stack spacing={2}>
          <Row>
            <FormNumber name="value" label={moneyLabel('Value ({currency})')} />
            <FormDate name="startDate" label="Effective from" />
            <FormDate name="endDate" label="Effective to" />
          </Row>
          <FormSwitch name="autoRenews" label="Renews automatically" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Owner and reminders')}>
        <Stack spacing={2}>
          <Row>
            <FormText name="owner" label="Owner" />
            <FormText name="ownerEmail" label="Remind" type="email" hint="Who is emailed before it ends." />
          </Row>
        </Stack>
      </MoreFields>
      <MoreFields title={t('Wording and notes')} defaultExpanded={Boolean(contract?.values.content)}>
        <Stack spacing={2}>
          <FormText name="documentUrl" label="Document link" />
          <FormText name="description" label="Description" multiline minRows={2} />
          <FormWording name="content" label="Content" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

type Dialog = 'edit' | 'sign' | 'archive' | 'delete' | null;

export function ContractView({ contract, onClose, onChanged }: Readonly<{ contract: PortalRecord; onClose: () => void; onChanged: (c: PortalRecord | null) => void }>) {
  const { org } = usePortal();
  const [c, setC] = useState(contract);
  const [dialog, setDialog] = useState<Dialog>(null);
  const type = useLabel('contracts', 'type');
  const status = useLabel('contracts', 'status');
  const signed = isSigned(c);
  const archived = c.values.status === 'archived';
  const changed = (next: PortalRecord) => { setC(next); setDialog(null); onChanged(next); };
  const locked = signed || Boolean(str(c.values.signatories));

  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="contract-title">
      <DialogTitle id="contract-title">{str(c.values.title)}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
            <StatusChip label={status(c.values.status)} tone={toneOf('status', str(c.values.status))} />
            <StatusChip label={signed ? 'Signed' : 'Unsigned'} tone={signed ? 'good' : 'warn'} />
          </Stack>
          {signed && <Alert severity="info">{LOCKED}</Alert>}
          <KeyValues
            items={[
              ['Number', str(c.values.contractNo) || '—'],
              ['Counterparty', str(c.values.counterparty) || '—'],
              ['Type', type(c.values.type) || '—'],
              ['Value', formatMoney(num(c.values.value))],
              ['Effective from', str(c.values.startDate) ? formatDate(str(c.values.startDate)) : '—'],
              ['Effective to', str(c.values.endDate) ? formatDate(str(c.values.endDate)) : '—'],
              ['Renews automatically', c.values.autoRenews ? 'Yes' : 'No'],
              ['Owner', str(c.values.owner) || '—'],
              ['Reminders go to', str(c.values.ownerEmail) || '—'],
              ['Signed', c.values.signedAt ? formatDateTime(str(c.values.signedAt)) : '—'],
            ]}
          />
          {str(c.values.documentUrl) && <Link href={str(c.values.documentUrl)} target="_blank" rel="noreferrer" variant="body2">Open the document</Link>}
          {str(c.values.description) && <Typography variant="body2" color="text.secondary">{str(c.values.description)}</Typography>}
          <Card title="Content">
            <WordingView content={str(c.values.content)} />
          </Card>
          <AttachmentLine module="contracts" record={c} locked={locked} onChanged={changed} />
          <SigningCard module="contracts" record={c} onChanged={changed} />
        </Stack>
      </DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap', gap: 1 }}>
        <Button color="inherit" disabled={archived} onClick={() => setDialog('archive')} sx={{ mr: 'auto' }}>Archive</Button>
        <Button color="inherit" component="a" href={api.pdf(org.slug, 'contracts', c.id)}>PDF</Button>
        <Button color="inherit" component="a" href={api.word(org.slug, 'contracts', c.id)}>Word</Button>
        <Button color="inherit" onClick={() => printWording(c)}>Print</Button>
        <Button color="error" onClick={() => setDialog('delete')}>Delete</Button>
        <Button color="inherit" disabled={signed} onClick={() => setDialog('edit')}>Edit</Button>
        <Button variant="contained" color="inherit" disabled={signed || archived} onClick={() => setDialog('sign')}>Sign</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {dialog === 'edit' && <ContractForm contract={c} onClose={() => setDialog(null)} onSaved={changed} />}
      {dialog === 'sign' && <SignDialog module="contracts" record={c} onClose={() => setDialog(null)} onSigned={changed} />}
      {dialog === 'archive' && (
        <Confirm title="Archive contract?" confirmLabel="Archive" onClose={() => setDialog(null)} onConfirm={async () => changed(await api.archiveContract(org.slug, c.id, c.version))}>
          “{str(c.values.title)}” stays on record with its signatures but is no longer in force.
        </Confirm>
      )}
      {dialog === 'delete' && (
        <Confirm
          title="Delete contract?" confirmLabel="Delete" danger onClose={() => setDialog(null)}
          onConfirm={async () => {
            await api.remove(org.slug, 'contracts', c);
            onChanged(null);
            onClose();
          }}
        >
          This deletes “{str(c.values.title)}”. Archive it instead to keep it on record. Only owners and admins can delete a signed contract.
        </Confirm>
      )}
    </Dialog>
  );
}
