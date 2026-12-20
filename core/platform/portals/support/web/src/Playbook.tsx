/**
 * The playbook: what the team says when customers ask, for its own eyes. A question is answered from it by AI, with the
 * entries the answer is from, or with "I don't know". Below it every entry, to search, open, add and change.
 */
import {
  Card, errorMessage, Form, FormDialog, FormSelect, FormSubmit, FormSwitch, FormTags, FormText, moduleApi, notifyError, type PortalRecord, recordApi, type RecordPage, request,
  SectionHeader, useApi, useChoices, useConfirm, useDebounced, usePortal, useSchemaForm, withQuery,
} from '@dashapp/platform-ui';
import ExpandMore from '@mui/icons-material/ExpandMore';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useRef, useState } from 'react';
import { askPlaybook, listPath, saveRecord, str, type PlaybookAnswer } from './api.ts';
import { Empty, Loading, Problem, SelectField } from './common.tsx';
import { useLiveReload } from './live.ts';
import { askPlaybookSchema, playbookSchema } from './schemas.ts';

const MODULE = 'playbook';

export function Playbook({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const categories = useChoices(MODULE, 'category');
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState('');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const found = useApi<RecordPage>(listPath(org.slug, MODULE, category ? { category } : {}, useDebounced(query, 300)));
  useLiveReload([MODULE], found.reload);
  const search = useRef<HTMLInputElement>(null);

  const remove = async (entry: PortalRecord) => {
    if (!await confirm({ title: `Delete “${str(entry.values.question)}”?`, message: 'The team and AI no longer find it.', destructive: true })) return;
    try {
      await request(withQuery(recordApi(org.slug, MODULE, entry.id), `version=${entry.version}`), { method: 'DELETE' });
      found.reload();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  /** Finds an entry an answer is from, below. */
  const show = (question: string) => {
    setCategory('');
    setQuery(question);
    search.current!.focus();
  };

  const entries = found.data;
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="What we say when customers ask. Only your team sees it."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New entry</Button>}
      />
      <AskCard onSource={show} />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <TextField label="Search the playbook" type="search" size="small" fullWidth value={query} onChange={(e) => setQuery(e.target.value)} inputRef={search} />
        <Box sx={{ minWidth: { sm: 220 } }}><SelectField label="Category" value={category} onChange={setCategory} options={categories.options} all="All categories" /></Box>
      </Stack>
      {!entries && (found.error ? <Problem error={found.error} retry={found.reload} /> : <Loading />)}
      {entries?.items.length === 0 && <Empty>{query || category ? 'Nothing in the playbook matches.' : 'The playbook is empty. Add what customers ask most, and what you say.'}</Empty>}
      <Box>
        {entries?.items.map((entry) => (
          <Accordion key={entry.id} disableGutters variant="outlined">
            <AccordionSummary expandIcon={<ExpandMore />}>
              <Box>
                <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{str(entry.values.question)}</Typography>
                <Typography variant="caption" color="text.secondary">{categories.label(entry.values.category)}{entry.values.active === false ? ' · Not in use' : ''}</Typography>
              </Box>
            </AccordionSummary>
            <AccordionDetails>
              <Typography sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{str(entry.values.answer)}</Typography>
              <Stack direction="row" spacing={1} sx={{ mt: 1 }}>
                <Button size="small" onClick={() => setEditing(entry)}>Edit</Button>
                <Button size="small" color="error" onClick={() => void remove(entry)}>Delete</Button>
              </Stack>
            </AccordionDetails>
          </Accordion>
        ))}
      </Box>
      {entries && entries.total > entries.items.length && <Typography variant="body2" color="text.secondary">The first {entries.items.length} of {entries.total}. Search to find the others.</Typography>}
      {editing && <EntryDialog entry={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); found.reload(); }} />}
    </Stack>
  );
}

function AskCard({ onSource }: Readonly<{ onSource: (question: string) => void }>) {
  const { org } = usePortal();
  const [said, setSaid] = useState<PlaybookAnswer | null>(null);
  const form = useSchemaForm(askPlaybookSchema, {
    defaultValues: { question: '' },
    onSubmit: async ({ question }) => {
      setSaid(null);
      setSaid(await askPlaybook(org.slug, question));
    },
  });
  return (
    <Card title="Ask the playbook">
      <Form form={form} spacing={1}>
        <FormText name="question" label="What does the customer ask?" size="small" hint="AI answers only from the entries below, and names them." />
        <Box><FormSubmit busyLabel="Reading the playbook…">Ask AI</FormSubmit></Box>
      </Form>
      <Box role="status" sx={{ mt: said ? 2 : 0 }}>
        {said && <Typography sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{said.answer}</Typography>}
        {said?.known && (
          <Stack spacing={0.5} sx={{ mt: 1, alignItems: 'flex-start' }}>
            <Typography variant="caption" color="text.secondary">From:</Typography>
            {said.sources.map((s) => <Button key={s.id} size="small" sx={{ textAlign: 'left' }} onClick={() => onSource(s.question)}>{s.question}</Button>)}
          </Stack>
        )}
      </Box>
    </Card>
  );
}

function EntryDialog({ entry, onClose, onDone }: Readonly<{ entry: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const categories = useChoices(MODULE, 'category');
  const v = entry?.values ?? {};
  const form = useSchemaForm(playbookSchema, {
    defaultValues: {
      question: str(v.question), answer: str(v.answer), category: str(v.category) || categories.initial('general'), tags: (v.tags ?? []) as string[], active: v.active !== false,
    },
    onSubmit: async (values) => {
      if (entry) await saveRecord(org.slug, MODULE, entry, values);
      else await request(moduleApi(org.slug, MODULE), { method: 'POST', body: { values } });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={entry ? 'Edit entry' : 'New entry'} onClose={onClose}>
      <FormText name="question" label="What customers ask" size="small" />
      <FormText name="answer" label="What we say" size="small" multiline minRows={4} />
      <FormSelect name="category" label="Category" size="small" options={categories.offered(str(v.category))} />
      <FormTags name="tags" label="Other words for it" hint="Words customers use for the same thing. Press Enter after each." />
      <FormSwitch name="active" label="In use" />
    </FormDialog>
  );
}
