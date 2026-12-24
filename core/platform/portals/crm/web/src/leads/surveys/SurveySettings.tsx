/**
 * Settings › Lead surveys: the surveys a lead can be sent or filled for. Each has a title, a lead type and category
 * (which pick it on the lead's Survey tab), an active switch and questions: a Section starts a new step; Text, Long
 * text, Date, Choice (one or several of the options), Rating (1 to 5) and Recommend us (0 to 10, for the NPS) are answered,
 * optionally required. Owners and admins change them; sharing with everybody and the numbers are in Survey results.
 */
import {
  Card, Empty, errorMessage, FormCheckbox, FormDialog, FormSelect, FormSwitch, FormText, Loading, notifyError, notifySuccess, Problem, SectionHeader, StatusChip, useApi,
  sectionPath, useConfirm, useFormScope, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import AddOutlined from '@mui/icons-material/AddOutlined';
import ArrowDownward from '@mui/icons-material/ArrowDownward';
import ArrowUpward from '@mui/icons-material/ArrowUpward';
import DeleteOutline from '@mui/icons-material/DeleteOutlined';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { labelOf, useLeadTypes, useOfferedLeadTypes } from '../../common.tsx';
import { moved } from '../../CustomFields.tsx';
import { surveySchema } from '../../schemas.ts';
import { deleteSurvey, saveSurvey, surveysPath, type Survey, type SurveyQuestionDef } from '../detail/tabsApi.ts';
import { stepsOf, SurveyPreview } from './SurveyPreview.tsx';

const KIND_LABEL: Record<SurveyQuestionDef['type'], string> = { SECTION: 'Section', TEXT: 'Text', TEXTAREA: 'Long text', DATE: 'Date', MCQ: 'Choice', RATING: 'Rating, 1 to 5', NPS: 'Recommend us, 0 to 10' };

export const blankQuestion = (type: SurveyQuestionDef['type'] = 'TEXT'): SurveyQuestionDef => ({ qid: '', type, label: '', help: '', required: false, multi: false, options: [] });
/** A question as its inputs hold it: the options as lines. */
const typed = ({ pictures = [], ...q }: SurveyQuestionDef) => ({ ...q, options: q.options.map((o, i) => (pictures[i] ? `${o} | ${pictures[i]}` : o)).join('\n') });

function QuestionRow({ index, count, onMove, onRemove }: Readonly<{ index: number; count: number; onMove: (to: number) => void; onRemove: () => void }>) {
  const at = `questions.${index}`;
  const type = useFormScope().watch(`${at}.type`) as SurveyQuestionDef['type'];
  return (
    <Paper variant="outlined" sx={{ p: 1.25 }} role="group" aria-label={`Question ${index + 1}`}>
      <Stack spacing={1}>
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: 'flex-start' }}>
          <FormSelect name={`${at}.type`} label="Type" fullWidth={false} sx={{ minWidth: 140 }} options={Object.entries(KIND_LABEL).map(([value, label]) => ({ value, label }))} />
          <FormText name={`${at}.label`} label={type === 'SECTION' ? 'Section title' : 'Question'} />
          <Stack direction="row">
            <IconButton aria-label="Move up" disabled={index === 0} onClick={() => onMove(index - 1)}><ArrowUpward fontSize="small" /></IconButton>
            <IconButton aria-label="Move down" disabled={index === count - 1} onClick={() => onMove(index + 1)}><ArrowDownward fontSize="small" /></IconButton>
            <IconButton aria-label={`Remove question ${index + 1}`} onClick={onRemove}><DeleteOutline fontSize="small" /></IconButton>
          </Stack>
        </Stack>
        {type !== 'SECTION' && (
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
            <FormText name={`${at}.help`} label="Help text (optional)" />
            <FormCheckbox name={`${at}.required`} label="Required" />
            {type === 'MCQ' && <FormCheckbox name={`${at}.multi`} label="Several answers" />}
          </Stack>
        )}
        {type === 'MCQ' && <FormText name={`${at}.options`} multiline minRows={2} label="Options (one per line)" hint="For a picture, write its address after the option: Red | https://…" />}
      </Stack>
    </Paper>
  );
}

function SurveyEditor({ survey, onClose, onSaved }: Readonly<{ survey: Survey | null; onClose: () => void; onSaved: () => void }>) {
  const types = useOfferedLeadTypes(survey?.category);
  const { org } = usePortal();
  const start = survey ?? { title: '', description: '', category: '', subCategory: '', active: true, cover: '', questions: [blankQuestion()] };
  const form = useSchemaForm(surveySchema, {
    defaultValues: {
      title: start.title, description: start.description, category: start.category, subCategory: start.subCategory, active: start.active, cover: start.cover ?? '',
      questions: start.questions.map(typed),
    },
    onSubmit: async (values) => {
      await saveSurvey(org.slug, values, survey?.id);
      notifySuccess('Survey saved.');
      onSaved();
    },
  });
  const questions = form.watch('questions');
  const [previewing, setPreviewing] = useState(false);
  const title = form.watch('title').trim() || 'Untitled survey';
  const steps = stepsOf(title, questions);
  /** A new list: messages belong to a place in it, so they go. */
  const put = (next: typeof questions) => {
    form.clearErrors();
    form.setValue('questions', next);
  };
  return (
    <>
      <FormDialog title={survey ? 'Edit survey' : 'New survey'} maxWidth="md" form={form} onClose={onClose}>
        <FormText name="title" label="Title" required />
        <FormText name="description" label="Description (optional)" multiline minRows={2} />
        <FormText name="cover" label="Cover picture address (optional)" hint="A wide picture above the survey, for example a public link from Uploads." />
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1}>
          <FormSelect name="category" label="Lead type" none="Every type" fullWidth={false} sx={{ minWidth: 200 }} options={types} />
          <FormText name="subCategory" label="Category (optional)" />
          <FormSwitch name="active" label="Active" />
        </Stack>
        <Typography variant="subtitle2">Questions</Typography>
        {questions.map((_, i) => (
          <QuestionRow key={i} index={i} count={questions.length} onMove={(to) => put(moved(questions, i, to))} onRemove={() => put(questions.filter((_q, j) => j !== i))} />
        ))}
        <Stack direction="row" spacing={1}>
          <Button size="small" color="inherit" startIcon={<AddOutlined />} onClick={() => put([...questions, typed(blankQuestion())])}>Add question</Button>
          <Button size="small" color="inherit" startIcon={<AddOutlined />} onClick={() => put([...questions, typed(blankQuestion('SECTION'))])}>Add section</Button>
          <Box sx={{ flexGrow: 1 }} />
          <Button size="small" color="inherit" disabled={steps.length === 0} onClick={() => setPreviewing(true)}>Preview</Button>
        </Stack>
      </FormDialog>
      {previewing && <SurveyPreview title={title} description={form.watch('description')} cover={form.watch('cover').trim()} steps={steps} onClose={() => setPreviewing(false)} />}
    </>
  );
}

export function SurveySettings({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const data = useApi<{ surveys: Survey[] }>(surveysPath(org.slug));
  const [editing, setEditing] = useState<Survey | 'new' | null>(null);
  const types = useLeadTypes();
  const typeLabel = (v: string) => (v ? labelOf(types, v) : 'Every type');

  const remove = async (s: Survey) => {
    if (!(await confirm({ title: `Delete ${s.title}?`, message: 'Its open link stops, and the responses that came through it are deleted. Answers already logged on leads stay.', confirmLabel: 'Delete', destructive: true }))) return;
    try { await deleteSurvey(org.slug, s.id); notifySuccess('Survey deleted.'); data.reload(); } catch (e) { notifyError(errorMessage(e)); }
  };

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Surveys to fill for a lead or send as a public link, picked by lead type and category." actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New survey</Button>} />
      {data.loading && !data.data && <Loading />}
      {data.error && !data.data && <Problem error={data.error} retry={data.reload} />}
      {data.data && data.data.surveys.length === 0 && <Empty>No surveys yet. Create one to use it on leads.</Empty>}
      {data.data?.surveys.map((s) => (
        <Card key={s.id} title={s.title} action={<StatusChip label={s.active ? 'Active' : 'Off'} tone={s.active ? 'good' : 'neutral'} />}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
            <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>
              {typeLabel(s.category)}{s.subCategory ? ` / ${s.subCategory}` : ''} · {s.questions.filter((q) => q.type !== 'SECTION').length} questions in {s.sections.length} step{s.sections.length === 1 ? '' : 's'}
            </Typography>
            <Button size="small" color="inherit" component={Link} to={`${sectionPath(org.slug, 'survey-results')}/${s.id}`}>Share and results</Button>
            <Button size="small" color="inherit" onClick={() => setEditing(s)}>Edit</Button>
            <Button size="small" color="error" onClick={() => void remove(s)}>Delete</Button>
          </Stack>
        </Card>
      ))}
      {editing && <SurveyEditor survey={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); data.reload(); }} />}
    </Stack>
  );
}
