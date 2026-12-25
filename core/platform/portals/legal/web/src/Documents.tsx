/**
 * Legal documents: each with a number, a type from a grouped list (or any other), its wording or an attached file,
 * and every earlier wording kept as a version. A document can be cloned, printed, saved as a PDF, switched off, sent
 * for signature and signed; once signed it is locked. `?open=<id>` opens one.
 */
import {
  Card, errorMessage, formatDateTime, FormDialog, FormField, FormText, KeyValues, LogView, notifyError, plainTextOf, type PortalRecord, StatusChip, useApi, usePortal,
  useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, isSigned, num, str, type Items } from './api.ts';
import { Confirm, Empty, Loading, OptionField, Problem, toneOf, useLabel, useModule, useOpened } from './common.tsx';
import { categoryOfType, DOCUMENT_TYPES, editDocumentSchema, newDocumentSchema } from './schemas.ts';
import { SignDialog } from './SignDialog.tsx';
import { AttachmentLine, SigningCard } from './Signing.tsx';
import { FormWording, printWording, toHtml, WordingView } from './wording.tsx';

export const LOCKED = 'This document is signed and can no longer be edited.';

export function Documents({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const module = useModule('documents');
  const [creating, setCreating] = useState(false);
  const { opened, problem, open: setOpen } = useOpened('documents');
  const [reloadKey, setReloadKey] = useState(0);
  const refresh = () => setReloadKey((k) => k + 1);
  const [row, setRow] = useState<{ doc: PortalRecord; does: 'edit' | 'sign' } | null>(null);
  const rowDone = () => { setRow(null); refresh(); };
  const turn = async (doc: PortalRecord) => {
    try {
      await api.setActive(org.slug, doc.id, doc.values.active === false, doc.version);
    } catch (e) {
      notifyError(errorMessage(e));
    }
    refresh();
  };
  const rowActions = (doc: PortalRecord) => {
    const name = str(doc.values.title);
    const signed = isSigned(doc);
    const onOff = doc.values.active === false ? 'Switch on' : 'Switch off';
    return (
      <>
        <Button size="small" color="inherit" disabled={signed} aria-label={`Edit ${name}`} onClick={() => setRow({ doc, does: 'edit' })}>Edit</Button>
        <Button size="small" color="inherit" disabled={signed} aria-label={`Sign ${name}`} onClick={() => setRow({ doc, does: 'sign' })}>Sign</Button>
        <Button size="small" color="inherit" aria-label={`${onOff} ${name}`} onClick={() => void turn(doc)}>{onOff}</Button>
      </>
    );
  };

  return (
    <Stack spacing={2}>
      <Typography variant="h1">{title}</Typography>
      {problem && <Problem error={problem} />}
      <LogView
        module={module}
        tabs={{ field: 'category', all: 'All documents' }}
        filters={['signingStatus']}
        columns={['title', 'documentNo', 'documentType', 'category', 'signingStatus', 'signedAt', 'editedBy', 'editedAt', 'versionCount', 'active']}
        tone={toneOf}
        reloadKey={reloadKey}
        onOpen={setOpen}
        rowActions={rowActions}
        empty="No documents yet. Create the first one."
        actions={<Button variant="contained" color="inherit" onClick={() => setCreating(true)}>New document</Button>}
      />
      {creating && (
        <DocumentForm
          document={null}
          onClose={() => setCreating(false)}
          onSaved={(doc) => { setCreating(false); refresh(); setOpen(doc); }}
        />
      )}
      {row?.does === 'edit' && <DocumentForm document={row.doc} onClose={() => setRow(null)} onSaved={rowDone} />}
      {row?.does === 'sign' && <SignDialog module="documents" record={row.doc} onClose={() => setRow(null)} onSigned={rowDone} />}
      {opened && (
        <DocumentDetail
          key={opened.id}
          document={opened}
          onClose={() => setOpen(null)}
          onChanged={(doc) => { refresh(); setOpen(doc); }}
        />
      )}
    </Stack>
  );
}

/** A new document, or the edit of an unsigned one. */
export function DocumentForm({ document, onClose, onSaved }: Readonly<{ document: PortalRecord | null; onClose: () => void; onSaved: (doc: PortalRecord) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(document ? editDocumentSchema : newDocumentSchema, {
    defaultValues: {
      title: str(document?.values.title),
      documentType: str(document?.values.documentType),
      category: str(document?.values.category) || 'other',
      description: str(document?.values.description),
      content: str(document?.values.content),
    },
    onSubmit: async (values) => onSaved(document ? await api.editDocument(org.slug, document.id, { ...values, version: document.version }) : await api.createDocument(org.slug, values)),
  });

  return (
    <FormDialog
      title={document ? 'Edit document' : 'New document'}
      description={document ? 'Saving new wording keeps the old one in the update history.' : undefined}
      submitLabel={document ? 'Save' : 'Create document'}
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      <FormText name="title" label="Document name" />
      <FormField<string> name="documentType">
        {({ value, onChange, onBlur, inputRef, error }) => (
          <Autocomplete
            freeSolo
            options={DOCUMENT_TYPES}
            groupBy={(o) => o.group}
            getOptionLabel={(o) => (typeof o === 'string' ? o : o.label)}
            inputValue={value}
            onBlur={onBlur}
            onInputChange={(_, type) => {
              onChange(type);
              const category = categoryOfType(type);
              if (category) form.setValue('category', category);
            }}
            renderInput={(params) => <TextField {...params} inputRef={inputRef} label="Document type" error={Boolean(error)} helperText={error ?? 'Pick one or type your own.'} />}
          />
        )}
      </FormField>
      <OptionField module="documents" field="category" />
      <FormText name="description" label="Description" multiline minRows={2} />
      <FormWording name="content" label="Content" />
    </FormDialog>
  );
}

type Dialog = 'edit' | 'sign' | 'delete' | null;

export function DocumentDetail({ document, onClose, onChanged }: Readonly<{ document: PortalRecord; onClose: () => void; onChanged: (doc: PortalRecord | null) => void }>) {
  const { org } = usePortal();
  const [doc, setDoc] = useState(document);
  const [dialog, setDialog] = useState<Dialog>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const versions = useApi<Items>(api.documentVersions(org.slug, doc.id));
  const category = useLabel('documents', 'category');
  const signed = isSigned(doc);
  const changed = (next: PortalRecord) => { setDoc(next); onChanged(next); versions.reload(); };
  const act = async (work: () => Promise<PortalRecord>) => {
    setProblem(null);
    try {
      changed(await work());
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };

  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="document-title">
      <DialogTitle id="document-title">{str(doc.values.title)}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={2}>
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
            <StatusChip label={signed ? 'Signed' : 'Unsigned'} tone={signed ? 'good' : 'warn'} />
            <StatusChip label={doc.values.active === false ? 'Inactive' : 'Active'} tone={doc.values.active === false ? 'neutral' : 'info'} />
          </Stack>
          {signed && <Alert severity="info">{LOCKED}</Alert>}
          {problem && <Alert severity="error">{problem}</Alert>}
          <KeyValues
            items={[
              ['Number', str(doc.values.documentNo) || '—'],
              ['Type', str(doc.values.documentType) || '—'],
              ['Category', category(doc.values.category) || '—'],
              ['Last updated', formatDateTime(doc.updatedAt)],
              ['Signed', doc.values.signedAt ? formatDateTime(str(doc.values.signedAt)) : '—'],
              ['Edits', String(num(doc.values.versionCount) ?? 0)],
            ]}
          />
          {str(doc.values.description) && <Typography variant="body2" color="text.secondary">{str(doc.values.description)}</Typography>}
          <Card title="Content">
            <WordingView content={str(doc.values.content)} />
          </Card>
          <AttachmentLine module="documents" record={doc} locked={signed || Boolean(str(doc.values.signatories))} onChanged={changed} />
          <SigningCard module="documents" record={doc} onChanged={changed} />
          <Card title="Update history">
            {versions.loading && !versions.data && <Loading />}
            {versions.error && <Problem error={versions.error} retry={versions.reload} />}
            {versions.data && versions.data.items.length === 0 && <Empty>No edits yet — this is the original version.</Empty>}
            {versions.data?.items.map((v) => (
              <Box key={v.id} sx={{ py: 1, borderTop: 1, borderColor: 'divider' }}>
                <Typography variant="body2" sx={{ fontWeight: 600 }}>
                  Version {num(v.values.versionNo) ?? '—'} · replaced {formatDateTime(v.createdAt)} by {str(v.values.editedBy) || 'someone'}
                </Typography>
                <Box tabIndex={0} role="group" aria-label={`Version ${num(v.values.versionNo) ?? ''}`} sx={{ maxHeight: 160, overflow: 'auto', color: 'text.secondary' }}><WordingView content={str(v.values.content)} empty="No wording." /></Box>
              </Box>
            ))}
          </Card>
        </Stack>
      </DialogContent>
      <DialogActions sx={{ flexWrap: 'wrap', gap: 1 }}>
        <FormControlLabel
          control={<Switch checked={doc.values.active !== false} onChange={(e) => void act(() => api.setActive(org.slug, doc.id, e.target.checked, doc.version))} />}
          label="Active"
          sx={{ mr: 'auto', ml: 1 }}
        />
        <Button color="inherit" component="a" href={api.pdf(org.slug, 'documents', doc.id)}>PDF</Button>
        <Button color="inherit" component="a" href={api.word(org.slug, 'documents', doc.id)}>Word</Button>
        <Button color="inherit" onClick={() => printWording(doc)}>Print</Button>
        <Button color="inherit" onClick={() => void navigator.clipboard?.writeText(plainTextOf(toHtml(str(doc.values.content))))}>Copy text</Button>
        <Button color="inherit" onClick={() => void act(() => api.cloneDocument(org.slug, doc.id))}>Clone</Button>
        <Button color="error" onClick={() => setDialog('delete')}>Delete</Button>
        <Button color="inherit" disabled={signed} onClick={() => setDialog('edit')}>Edit</Button>
        <Button variant="contained" color="inherit" disabled={signed} onClick={() => setDialog('sign')}>Sign</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
      {dialog === 'edit' && <DocumentForm document={doc} onClose={() => setDialog(null)} onSaved={(d) => { setDialog(null); changed(d); }} />}
      {dialog === 'sign' && <SignDialog module="documents" record={doc} onClose={() => setDialog(null)} onSigned={(d) => { setDialog(null); changed(d); }} />}
      {dialog === 'delete' && (
        <Confirm
          title="Delete document?"
          confirmLabel="Delete"
          danger
          onClose={() => setDialog(null)}
          onConfirm={async () => {
            await api.remove(org.slug, 'documents', doc);
            setDialog(null);
            onChanged(null);
            onClose();
          }}
        >
          This permanently deletes “{str(doc.values.title)}” and its history.
        </Confirm>
      )}
    </Dialog>
  );
}
