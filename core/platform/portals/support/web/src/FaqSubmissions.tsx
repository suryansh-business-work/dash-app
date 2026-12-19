/**
 * FAQ submissions: questions people asked from the help pages. A new one is answered and published as an FAQ in one
 * step, or set aside, also many at once.
 */
import { type BulkAction, errorMessage, FormDialog, FormSelect, FormSwitch, FormText, notifyError, type PortalRecord, SectionHeader, useChoices, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useCallback, useMemo, useRef, useState } from 'react';
import { convertQuestion, ignoreQuestion, str } from './api.ts';
import { Chip } from './common.tsx';
import { QueueTable, useRowsAction, type Cells } from './QueueTable.tsx';
import { faqSchema } from './schemas.ts';

const STATUSES = [
  { value: 'new', label: 'New' },
  { value: 'converted', label: 'Converted' },
  { value: 'ignored', label: 'Ignored' },
];
const SHOWN = ['question', 'email', 'page', 'createdAt', 'status'];
const CELLS: Cells = {
  email: (s) => str(s.values.email) || 'Anonymous',
  page: (s) => str(s.values.page) || '—',
  status: (s) => <Chip value={s.values.status} />,
};
const questions = (n: number) => `${n} ${n === 1 ? 'question' : 'questions'}`;

export function FaqSubmissions({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [converting, setConverting] = useState<PortalRecord | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const act = useRowsAction('faq-submissions', reload);
  const bulk = useMemo<BulkAction<PortalRecord>[]>(() => [
    { id: 'ignore', label: 'Ignore', confirm: (n) => `Set ${questions(n)} aside?`, run: (s) => act(s, 'ignore', (n) => `${questions(n)} set aside`) },
  ], [act]);
  const actions = useCallback((s: PortalRecord) => {
    const ignore = async () => {
      try {
        await ignoreQuestion(org.slug, s.id);
        reload.current?.();
      } catch (error) {
        notifyError(errorMessage(error));
      }
    };
    if (str(s.values.status) === 'converted') return null;
    return (
      <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
        <Button size="small" onClick={() => setConverting(s)}>Answer as FAQ</Button>
        {str(s.values.status) === 'new' && <Button size="small" color="inherit" onClick={() => void ignore()}>Ignore</Button>}
      </Stack>
    );
  }, [org.slug]);

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Questions people asked; answer the good ones as FAQs." />
      <QueueTable
        module="faq-submissions"
        ariaLabel="Questions"
        shown={SHOWN}
        cells={CELLS}
        createdLabel="Asked"
        statuses={STATUSES}
        startStatus="new"
        nameField="question"
        actions={actions}
        bulkActions={bulk}
        reloadRef={reload}
        emptyText="No questions here."
        searchPlaceholder="Question, email or page"
      />
      {converting && (
        <ConvertDialog
          submission={converting}
          onClose={() => setConverting(null)}
          onDone={() => {
            setConverting(null);
            reload.current?.();
          }}
        />
      )}
    </Stack>
  );
}

export function ConvertDialog({ submission, onClose, onDone }: Readonly<{ submission: PortalRecord; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const categories = useChoices('faqs', 'category');
  const form = useSchemaForm(faqSchema, {
    defaultValues: { question: str(submission.values.question), answer: '', category: categories.initial('general'), active: true },
    onSubmit: async (values) => {
      await convertQuestion(org.slug, submission.id, values);
      onDone();
    },
  });
  return (
    <FormDialog form={form} title="Answer as FAQ" submitLabel="Publish FAQ" onClose={onClose}>
      <FormText name="question" label="Question" size="small" />
      <FormText name="answer" label="Answer" size="small" multiline minRows={4} />
      <FormSelect name="category" label="Category" size="small" options={categories.offered(form.watch('category'))} />
      <FormSwitch name="active" label="Show it on the help pages" />
    </FormDialog>
  );
}
