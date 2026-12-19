/** Letters: the organization's templates, and a letter for one person made from one of them as a PDF. */
import {
  Card, DataTable, downloadBlob, errorMessage, Form, FormAutocomplete, FormCheckbox, FormDialog, FormSelect, FormSubmit, FormText, notifyError, notifySuccess, rules, SectionHeader, sectionPath, UrlTabs, useApi,
  useChoices, useConfirm, useFormScope, useSchemaForm, y, type DataColumn, type FormOption,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { hrApi, hrDelete, hrFile, hrPost, hrPut } from '../api.ts';
import { Loaded, NoAccess, peopleOptions, Row, useHr } from '../common.tsx';
import { useEmployees } from '../people/fields.tsx';

type Template = { id: string; name: string; kind: string; title: string; text: string };
export type LetterBook = { version: number; templates: Template[]; variables: FormOption[] };
type Letter = { employee: string; kind: string; title: string; text: string; share: boolean; email: boolean };
type Issued = { document: string; title: string; shared: boolean; emailedTo: string | null };

const words = { kind: y.string().required('Choose a kind'), title: rules.text(150).required('Give it a title'), text: rules.text(20_000).required('Write the letter') };
export const templateSchema = y.object({ name: rules.text(80).required('Give it a name'), ...words });
export const draftSchema = y.object({ employee: y.string().required('Choose the person'), template: y.string().required('Choose a template') });
export const letterSchema = y.object({ employee: y.string().required(), ...words, share: y.boolean().required(), email: y.boolean().required() });

const SHAPE = 'A line that starts with “# ” is a heading, one with “- ” an item of a list. An empty line starts a new paragraph.';

function Words({ hint = SHAPE }: Readonly<{ hint?: string }>) {
  const kinds = useChoices('documents', 'kind');
  return (
    <>
      <Row>
        <FormText name="title" label="Title" required hint="Stands above the letter." />
        <FormSelect name="kind" label="Kind of document" required options={kinds.offered(useFormScope().watch('kind'))} />
      </Row>
      <FormText name="text" label="Text" required multiline minRows={12} hint={hint} />
    </>
  );
}

type DialogProps = Readonly<{ org: string; book: LetterBook; entry: Template | null; onClose: () => void; onDone: () => void }>;

function TemplateDialog({ org, book, entry, onClose, onDone }: DialogProps) {
  const kinds = useChoices('documents', 'kind');
  const form = useSchemaForm(templateSchema, {
    defaultValues: { name: entry?.name ?? '', kind: entry?.kind ?? kinds.initial('letter'), title: entry?.title ?? '', text: entry?.text ?? '' },
    onSubmit: async (values) => {
      const body = { version: book.version, ...values };
      await (entry ? hrPut(org, `letter-templates/${encodeURIComponent(entry.id)}`, body) : hrPost(org, 'letter-templates', body));
      onDone();
    },
  });
  return (
    <FormDialog title={entry ? `Edit ${entry.name}` : 'New template'} maxWidth="md" form={form} onClose={onClose}>
      <FormText name="name" label="Name of the template" required />
      <Words />
      <Stack spacing={1} role="group" aria-label="Details to fill in">
        <Typography variant="body2" color="text.secondary">These are filled in for each person. Choose one to add it to the end of the text. Anything else in double braces is not allowed.</Typography>
        <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>
          {book.variables.map((v) => <Chip key={v.value} label={v.label} onClick={() => form.setValue('text', `${form.getValues('text')}{{${v.value}}}`, { shouldDirty: true })} />)}
        </Stack>
      </Stack>
    </FormDialog>
  );
}

function Templates({ org, book, reload }: Readonly<{ org: string; book: LetterBook; reload: () => void }>) {
  const kinds = useChoices('documents', 'kind');
  const confirm = useConfirm();
  const [open, setOpen] = useState<Template | 'new' | null>(null);
  const remove = async (t: Template) => {
    if (!(await confirm({ title: `Remove “${t.name}”?`, message: 'Letters made from it stay.', confirmLabel: 'Remove', destructive: true }))) return;
    try {
      await hrDelete(org, `letter-templates/${encodeURIComponent(t.id)}`);
      notifySuccess(`“${t.name}” is removed.`);
      reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const columns: DataColumn<Template>[] = [
    { field: 'name', header: 'Name', hideable: false },
    { field: 'kind', header: 'Kind', value: (t) => kinds.label(t.kind) },
    { field: 'title', header: 'Title' },
    {
      field: 'actions', header: 'Actions', type: 'actions', render: (t) => (
        <Stack direction="row" spacing={1}>
          <Button size="small" color="inherit" variant="outlined" aria-label={`Edit ${t.name}`} onClick={() => setOpen(t)}>Edit</Button>
          <Button size="small" color="error" aria-label={`Remove ${t.name}`} onClick={() => void remove(t)}>Remove</Button>
        </Stack>
      ),
    },
  ];
  return (
    <>
      <DataTable tableId="hr-letter-templates" ariaLabel="Templates" columns={columns} rows={book.templates} getRowId={(t) => t.id} savedViews={false} emptyText="No template yet."
        toolbarActions={<Button variant="contained" color="inherit" onClick={() => setOpen('new')}>New template</Button>} />
      {open && <TemplateDialog org={org} book={book} entry={open === 'new' ? null : open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); notifySuccess('Saved.'); reload(); }} />}
    </>
  );
}

/** The filled-in letter: read it, change it, look at the PDF, then issue it. */
function LetterForm({ org, letter, missing, variables, onIssued }: Readonly<{ org: string; letter: Letter; missing: string[]; variables: FormOption[]; onIssued: (made: Issued) => void }>) {
  const form = useSchemaForm(letterSchema, {
    defaultValues: { ...letter, share: true, email: false },
    onSubmit: async (values) => onIssued(await hrPost<Issued>(org, 'letters', values)),
  });
  const preview = async () => {
    try {
      downloadBlob(await hrFile(org, 'letters/preview', form.getValues()), 'letter-preview.pdf');
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const names = missing.map((m) => variables.find((v) => v.value === m)?.label ?? m);
  return (
    <Card title="The letter">
      <Form form={form} label="The letter">
        {missing.length > 0 && <Alert severity="warning">Not on record, so fill it in yourself: {names.join(', ')}.</Alert>}
        <Words />
        <FormCheckbox name="share" label="Show it on their Employee portal" />
        <FormCheckbox name="email" label="Also send it by email" />
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <FormSubmit busyLabel="Making the PDF…">Make the letter</FormSubmit>
          <Button variant="outlined" color="inherit" onClick={() => void preview()}>Preview the PDF</Button>
        </Stack>
      </Form>
    </Card>
  );
}

function Write({ org, book }: Readonly<{ org: string; book: LetterBook }>) {
  const staff = useEmployees(org);
  const [draft, setDraft] = useState<{ missing: string[]; letter: Letter; at: number } | null>(null);
  const [made, setMade] = useState<Issued | null>(null);
  const form = useSchemaForm(draftSchema, {
    defaultValues: { employee: '', template: '' },
    onSubmit: async (values) => {
      const found = await hrPost<{ missing: string[]; letter: Letter }>(org, 'letters/draft', values);
      setMade(null);
      setDraft((before) => ({ ...found, at: (before?.at ?? 0) + 1 }));
    },
  });
  return (
    <Stack spacing={1.5}>
      <Card title="For whom">
        <Form form={form}>
          <Row>
            <FormAutocomplete name="employee" label="Employee" required options={peopleOptions(staff)} />
            <FormSelect name="template" label="Template" required options={book.templates.map((t) => ({ value: t.id, label: t.name }))} />
          </Row>
          <FormSubmit busyLabel="Filling it in…">Fill in the letter</FormSubmit>
        </Form>
      </Card>
      {made && (
        <Alert severity="success">
          “{made.title}” is with their <Link component={RouterLink} to={sectionPath(org, 'documents')}>documents</Link>.{made.shared && ' They see it on the Employee portal.'}{made.emailedTo && ` It is on its way to ${made.emailedTo}.`}
        </Alert>
      )}
      {draft && <LetterForm key={draft.at} org={org} letter={draft.letter} missing={draft.missing} variables={book.variables} onIssued={(issued) => { setMade(issued); setDraft(null); }} />}
    </Stack>
  );
}

export function Letters({ title }: Readonly<{ title: string }>) {
  const { org, canAct } = useHr();
  const state = useApi<LetterBook>(canAct ? hrApi(org, 'letters') : null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description={canAct ? 'Offer letters, experience letters and others from a template, as a PDF on the person’s documents.' : undefined} />
      {canAct ? (
        <Loaded state={state}>
          {(book) => (
            <UrlTabs label={title} items={[
              { value: 'write', label: 'Write a letter', content: <Write org={org} book={book} /> },
              { value: 'templates', label: 'Templates', content: <Templates org={org} book={book} reload={state.reload} /> },
            ]} />
          )}
        </Loaded>
      ) : <NoAccess />}
    </Stack>
  );
}
