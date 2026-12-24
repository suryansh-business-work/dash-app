/** A survey as the public page shows it, while it is still being written: answers can be tried, nothing is saved. */
import { notifySuccess, SurveyStepper, type SurveyAnswers, type SurveySection } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Box from '@mui/material/Box';
import { useState } from 'react';
import { choicesOf, type SurveyQuestionDef } from '../detail/tabsApi.ts';
import { SurveyIntro } from './publicParts.tsx';

/** A question as the form holds it: its options one per line. */
export type TypedQuestion = Omit<SurveyQuestionDef, 'options' | 'pictures'> & { options: string };

/** A number as its box holds it while somebody types. */
const bound = (v: unknown) => (v === null || v === undefined || v === '' ? undefined : Number(v));
const upTo = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => String(from + i));
const choices = (q: TypedQuestion) => choicesOf(q.options.split('\n'));

const kindOf = (q: TypedQuestion): SurveySection['questions'][number]['kind'] => {
  switch (q.type) {
    case 'EMAIL': return 'email';
    case 'PHONE': return 'phone';
    case 'NUMBER': return 'number';
    case 'DROPDOWN': return 'dropdown';
    case 'TEXTAREA': return 'textarea';
    case 'DATE': return 'date';
    case 'MCQ': return q.multi ? 'multi' : 'single';
    case 'YESNO':
    case 'RATING':
    case 'NPS': return 'single';
    default: return 'text';
  }
};
const optionsOf = (q: TypedQuestion) => {
  if (q.type === 'YESNO') return ['Yes', 'No'];
  if (q.type === 'RATING') return upTo(1, bound(q.max) ?? 5);
  return q.type === 'NPS' ? upTo(0, 10) : choices(q).options;
};

/** The steps the server makes of the questions: a Section starts one, and one without questions is left out. */
export function stepsOf(title: string, questions: readonly TypedQuestion[]): SurveySection[] {
  const steps: Array<{ key: string; title: string; questions: Array<SurveySection['questions'][number]> }> = [];
  questions.forEach((q, i) => {
    const label = q.label.trim() || `Question ${i + 1}`;
    if (q.type === 'SECTION') {
      steps.push({ key: `s${i}`, title: label, questions: [] });
      return;
    }
    if (steps.length === 0) steps.push({ key: 'intro', title, questions: [] });
    steps.at(-1)!.questions.push({ key: `q${i}`, label, kind: kindOf(q), required: q.required, options: optionsOf(q), pictures: q.type === 'MCQ' ? choices(q).pictures : undefined, hint: q.help || undefined, placeholder: q.placeholder || undefined, min: q.type === 'NUMBER' ? bound(q.min) : undefined, max: q.type === 'NUMBER' ? bound(q.max) : undefined });
  });
  return steps.filter((s) => s.questions.length > 0);
}

export function SurveyPreview({ title, description, cover, progress, steps, onClose }: Readonly<{ title: string; description: string; cover: string; progress: boolean; steps: SurveySection[]; onClose: () => void }>) {
  const [answers, setAnswers] = useState<SurveyAnswers>({});
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby="survey-preview">
      <DialogTitle id="survey-preview">Preview</DialogTitle>
      <DialogContent>
        <SurveyIntro title={title} description={description} cover={cover} />
        <Box sx={{ mt: 3 }}>
          <SurveyStepper sections={steps} progress={progress} answers={answers} onChange={setAnswers} onSubmit={() => { notifySuccess('This is a preview, so nothing was sent.'); onClose(); }} />
        </Box>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Close the preview</Button></DialogActions>
    </Dialog>
  );
}
