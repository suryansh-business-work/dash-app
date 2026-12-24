import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControl from '@mui/material/FormControl';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormGroup from '@mui/material/FormGroup';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import LinearProgress from '@mui/material/LinearProgress';
import MenuItem from '@mui/material/MenuItem';
import Radio from '@mui/material/Radio';
import RadioGroup from '@mui/material/RadioGroup';
import Stack from '@mui/material/Stack';
import Step from '@mui/material/Step';
import StepButton from '@mui/material/StepButton';
import Stepper from '@mui/material/Stepper';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useTheme } from '@mui/material/styles';
import { useRef, useState } from 'react';
import { t } from '../i18n/texts.ts';

export type SurveyQuestion = {
  key: string;
  label: string;
  kind: 'text' | 'textarea' | 'email' | 'phone' | 'number' | 'date' | 'dropdown' | 'single' | 'multi';
  required?: boolean;
  options?: readonly string[];
  /** A picture's address for each option, in the same order; empty for one without. */
  pictures?: readonly string[];
  hint?: string;
  /** An example in an empty box. */
  placeholder?: string;
  /** The smallest and the largest number. */
  min?: number;
  max?: number;
  /** Most characters for text answers. */
  maxLength?: number;
};
export type SurveySection = { key: string; title: string; description?: string; questions: readonly SurveyQuestion[] };
export type SurveyAnswers = Record<string, string | string[]>;

const answered = (value: string | string[] | undefined) => (Array.isArray(value) ? value.length > 0 : (value ?? '').trim() !== '');

/** "Please answer <label>" for each required question of a section left empty, keyed by question. */
export function missingAnswers(section: SurveySection, answers: SurveyAnswers): Record<string, string> {
  return Object.fromEntries(section.questions.filter((q) => q.required && !answered(answers[q.key])).map((q) => [q.key, t('Please answer {{question}}', { question: q.label })]));
}

const EMAIL = /^[^\s@<>]+@[^\s@<>.]+(\.[^\s@<>.]+)+$/;
const wrong = (q: SurveyQuestion, value: string): string | null => {
  if (q.kind === 'email' && !EMAIL.test(value)) return t('Enter an email address');
  if (q.kind === 'phone' && !/^\+?\d[\d -]{5,18}$/.test(value)) return t('Enter a phone number');
  if (q.kind !== 'number') return null;
  const given = Number(value);
  if (Number.isNaN(given)) return t('Enter a number');
  if (q.min !== undefined && given < q.min) return t('Enter {{number}} or more', { number: q.min });
  return q.max !== undefined && given > q.max ? t('Enter {{number}} or less', { number: q.max }) : null;
};

/** What is wrong with the answers given in a section: no email address, a number out of bounds. Keyed by question. */
export function wrongAnswers(section: SurveySection, answers: SurveyAnswers): Record<string, string> {
  return Object.fromEntries(section.questions.flatMap((q) => {
    const value = answers[q.key];
    const problem = typeof value === 'string' && value.trim() ? wrong(q, value.trim()) : null;
    return problem ? [[q.key, problem]] : [];
  }));
}

/** The box a typed answer goes in, by kind. */
const BOX: Partial<Record<SurveyQuestion['kind'], { type?: string; inputMode?: 'numeric' | 'decimal' | 'tel' | 'email' }>> = {
  text: {}, textarea: {}, date: { type: 'date' }, email: { type: 'email', inputMode: 'email' }, phone: { type: 'tel', inputMode: 'tel' }, number: { inputMode: 'decimal' }, dropdown: {},
};

export type SurveyStepperProps = Readonly<{
  sections: readonly SurveySection[];
  answers: SurveyAnswers;
  onChange: (answers: SurveyAnswers) => void;
  onSubmit: (answers: SurveyAnswers) => void | Promise<void>;
  submitLabel?: string;
  disabled?: boolean;
  /** Shows a bar with how much is answered. */
  progress?: boolean;
}>;

/**
 * A questionnaire one section per step: text, long text, date (`YYYY-MM-DD`), email, phone, number, dropdown, one-choice and many-choice questions. Next checks the
 * step's required questions ("Please answer …") before moving on; steps already reached can be revisited.
 */
export function SurveyStepper({ sections, answers, onChange, onSubmit, submitLabel = t('Submit'), disabled, progress }: SurveyStepperProps) {
  const theme = useTheme();
  const narrow = useMediaQuery(theme.breakpoints.down('sm'));
  const [active, setActive] = useState(0);
  const [reached, setReached] = useState(0);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState('');
  const heading = useRef<HTMLHeadingElement>(null);
  const section = sections[active]!;
  const last = active === sections.length - 1;
  const all = sections.flatMap((s) => s.questions);
  const done = Math.round((all.filter((q) => answered(answers[q.key])).length / all.length) * 100);

  const set = (key: string, value: string | string[]) => {
    onChange({ ...answers, [key]: value });
    if (errors[key]) setErrors(({ [key]: _gone, ...rest }) => rest);
  };
  const goTo = (index: number) => {
    setActive(index);
    setErrors({});
    requestAnimationFrame(() => heading.current?.focus());
  };
  const next = async () => {
    const missing = { ...missingAnswers(section, answers), ...wrongAnswers(section, answers) };
    setErrors(missing);
    const first = section.questions.find((q) => missing[q.key])?.key;
    if (first) {
      document.getElementById(`survey-${first}`)?.focus();
      return;
    }
    if (!last) {
      setReached((r) => Math.max(r, active + 1));
      goTo(active + 1);
      return;
    }
    setBusy(true);
    setFailure('');
    try {
      await onSubmit(answers);
    } catch (err) {
      setFailure((err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const field = (q: SurveyQuestion) => {
    const id = `survey-${q.key}`;
    const error = errors[q.key];
    const value = answers[q.key];
    const box = BOX[q.kind];
    const options = q.options ?? [];
    if (box) {
      return (
        <TextField key={q.key} id={id} label={q.label} required={q.required} value={typeof value === 'string' ? value : ''} onChange={(e) => set(q.key, e.target.value)}
          multiline={q.kind === 'textarea'} minRows={q.kind === 'textarea' ? 3 : undefined} error={Boolean(error)} helperText={error ?? q.hint} disabled={disabled}
          type={box.type} placeholder={q.placeholder} select={q.kind === 'dropdown'} fullWidth
          slotProps={{ htmlInput: { maxLength: q.maxLength, inputMode: box.inputMode }, inputLabel: q.kind === 'date' ? { shrink: true } : undefined }}>
          {q.kind === 'dropdown' && [...(q.required ? [] : ['']), ...options].map((o) => <MenuItem key={o} value={o}>{o || t('No answer')}</MenuItem>)}
        </TextField>
      );
    }
    const list = Array.isArray(value) ? value : [];
    const pictured = q.pictures?.some(Boolean);
    const grid = pictured ? { display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(150px, 1fr))', gap: 1.5, mt: 1 } : undefined;
    const label = (option: string, i: number) => (q.pictures?.[i] ? (
      <>
        <Box component="img" src={q.pictures[i]} alt="" loading="lazy" sx={{ display: 'block', width: '100%', height: 110, objectFit: 'cover', borderRadius: 1, mb: 0.5 }} />
        {option}
      </>
    ) : option);
    const card = pictured ? { m: 0, p: 1, border: 1, borderColor: 'divider', borderRadius: 1, alignItems: 'flex-end', '& .MuiFormControlLabel-label': { flexGrow: 1, minWidth: 0 } } : undefined;
    return (
      <FormControl key={q.key} component="fieldset" error={Boolean(error)} required={q.required} disabled={disabled}>
        <FormLabel component="legend">{q.label}</FormLabel>
        {q.kind === 'single' ? (
          <RadioGroup sx={grid} value={typeof value === 'string' ? value : ''} onChange={(e) => set(q.key, e.target.value)}>
            {options.map((o, i) => <FormControlLabel key={o} value={o} sx={card} control={<Radio id={i === 0 ? id : undefined} />} label={label(o, i)} />)}
          </RadioGroup>
        ) : (
          <FormGroup sx={grid}>
            {options.map((o, i) => (
              <FormControlLabel key={o} sx={card} label={label(o, i)} control={<Checkbox id={i === 0 ? id : undefined} checked={list.includes(o)} onChange={(e) => set(q.key, e.target.checked ? [...list, o] : list.filter((x) => x !== o))} />} />
            ))}
          </FormGroup>
        )}
        <FormHelperText>{error ?? q.hint}</FormHelperText>
      </FormControl>
    );
  };

  return (
    <Box>
      {progress && (
        <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', mb: 2 }}>
          <LinearProgress variant="determinate" value={done} aria-label={t('Answered')} sx={{ flexGrow: 1, height: 6, borderRadius: 3 }} />
          <Typography variant="caption" color="text.secondary">{done}%</Typography>
        </Stack>
      )}
      <Stepper nonLinear activeStep={active} orientation={narrow ? 'vertical' : 'horizontal'} sx={{ mb: 3 }}>
        {sections.map((s, i) => (
          <Step key={s.key} completed={i < reached && i !== active} disabled={i > reached}>
            <StepButton onClick={() => goTo(i)}>{s.title}</StepButton>
          </Step>
        ))}
      </Stepper>
      <Typography ref={heading} tabIndex={-1} variant="h6" component="h2" sx={{ outline: 'none' }}>{section.title}</Typography>
      {section.description && <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>{section.description}</Typography>}
      <Typography variant="caption" color="text.secondary">{t('Step {{step}} of {{count}}', { step: active + 1, count: sections.length })}</Typography>
      <Stack spacing={2.5} sx={{ mt: 2 }}>{section.questions.map(field)}</Stack>
      {failure && <Alert severity="error" sx={{ mt: 2 }}>{failure}</Alert>}
      <Stack direction="row" sx={{ mt: 3, gap: 1, justifyContent: 'space-between' }}>
        <Button color="inherit" disabled={active === 0 || busy} onClick={() => goTo(active - 1)}>{t('Back')}</Button>
        <Button variant="contained" disabled={busy || disabled} onClick={() => void next()}>{last ? (busy ? t('Submitting…') : submitLabel) : t('Next')}</Button>
      </Stack>
    </Box>
  );
}
