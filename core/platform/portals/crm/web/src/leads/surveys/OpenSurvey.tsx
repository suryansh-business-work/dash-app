/**
 * A survey anybody with its link can answer (`/s/:token`). Without a name the answers go out at the last step; with a
 * proven address, an email and then the code from it follow. Answers are kept while somebody types, so a reload goes
 * on where it stopped, and the team sees where people stop.
 */
import { errorMessage, Form, FormSubmit, FormText, SurveyStepper, useSchemaForm, type SurveyAnswers } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useRef, useState } from 'react';
import { surveyCodeSchema, surveyEmailSchema } from '../../schemas.ts';
import { act, deviceOf, sourceOf, type Begun, type OpenPage, type Sent } from './openApi.ts';
import { SurveyIntro, toSections } from './publicParts.tsx';

/** Typing that pauses this long is kept. */
const PAUSE = 600;

const keyOf = (token: string) => `crm_survey_visit_${token}`;
/** This tab's visit: a private window may not let a page keep anything. */
const visits = {
  read(token: string) {
    try { return window.sessionStorage.getItem(keyOf(token)) ?? ''; } catch { return ''; }
  },
  write(token: string, visit: string) {
    try { window.sessionStorage.setItem(keyOf(token), visit); } catch { /* the page works without it */ }
  },
};

type Step = { at: 'opening' } | { at: 'failed'; message: string } | { at: 'answers' } | { at: 'email' } | { at: 'code'; email: string } | { at: 'done'; note: string };

function EmailStep({ email, onSend, onBack }: Readonly<{ email: string; onSend: (email: string) => Promise<void>; onBack: () => void }>) {
  const form = useSchemaForm(surveyEmailSchema, { defaultValues: { email }, onSubmit: (v) => onSend(v.email) });
  return (
    <Form form={form} label="Your email address" sx={{ mt: 3 }}>
      <Typography variant="h6" component="h2">Your email address</Typography>
      <Typography variant="body2" color="text.secondary">We send a code to it, so your answers count as yours, and a copy of what you sent.</Typography>
      <FormText name="email" label="Email address" type="email" autoComplete="email" required />
      <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 1 }}>
        <Button color="inherit" onClick={onBack}>Back to your answers</Button>
        <FormSubmit color="primary" busyLabel="Sending…">Send the code</FormSubmit>
      </Stack>
    </Form>
  );
}

function CodeStep({ email, onCode, onAgain, onBack }: Readonly<{ email: string; onCode: (code: string) => Promise<void>; onAgain: () => Promise<unknown>; onBack: () => void }>) {
  const [note, setNote] = useState<{ severity: 'success' | 'error'; text: string } | null>(null);
  const form = useSchemaForm(surveyCodeSchema, { defaultValues: { code: '' }, onSubmit: (v) => onCode(v.code) });
  const again = () => onAgain().then(() => setNote({ severity: 'success', text: 'A new code is on its way.' }), (e: unknown) => setNote({ severity: 'error', text: errorMessage(e) }));
  return (
    <Form form={form} label="Enter the code" sx={{ mt: 3 }}>
      <Typography variant="h6" component="h2">Enter the code</Typography>
      <Typography variant="body2" color="text.secondary">We sent six digits to {email}. Your answers count when you enter them. Look in the spam folder too.</Typography>
      <FormText name="code" label="Code" autoComplete="one-time-code" required slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
      {note && <Alert severity={note.severity}>{note.text}</Alert>}
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
        <Button color="inherit" onClick={onBack}>Use another address</Button>
        <Button color="inherit" onClick={() => void again()}>Send a new code</Button>
        <Box sx={{ flexGrow: 1 }} />
        <FormSubmit color="primary" busyLabel="Checking…">Confirm</FormSubmit>
      </Stack>
    </Form>
  );
}

export function OpenSurvey({ token, page }: Readonly<{ token: string; page: OpenPage }>) {
  const [step, setStep] = useState<Step>({ at: 'opening' });
  const [answers, setAnswers] = useState<SurveyAnswers>({});
  const [email, setEmail] = useState('');
  const visit = useRef('');
  const pause = useRef<ReturnType<typeof setTimeout>>(undefined);
  const alive = useRef(true);

  const begin = useCallback(async (known: string) => {
    setStep({ at: 'opening' });
    try {
      const source = sourceOf(window.location.search);
      const b = await act<Begun>(token, { action: 'open', visit: known, source, device: deviceOf(window.navigator.userAgent, window.innerWidth) });
      if (!alive.current) return;
      visit.current = b.visit;
      visits.write(token, b.visit);
      setAnswers(b.answers);
      setStep(b.state === 'done' ? { at: 'done', note: 'You have already sent your answers. Thank you!' } : { at: 'answers' });
    } catch (e) {
      if (alive.current) setStep({ at: 'failed', message: errorMessage(e) });
    }
  }, [token]);

  useEffect(() => {
    alive.current = true;
    void begin(visits.read(token));
    return () => {
      alive.current = false;
      clearTimeout(pause.current);
    };
  }, [begin, token]);

  const typed = (next: SurveyAnswers) => {
    setAnswers(next);
    clearTimeout(pause.current);
    // Not kept is not lost: the last step sends every answer again.
    pause.current = setTimeout(() => { act(token, { action: 'save', visit: visit.current, answers: next }).catch(() => undefined); }, PAUSE);
  };
  const thanks = page.thanks || 'Thank you! Your answers were sent.';
  const finish = async (address: string) => {
    clearTimeout(pause.current);
    const sent = await act<Sent>(token, { action: 'finish', visit: visit.current, answers, email: address });
    setStep(sent.state === 'done' ? { at: 'done', note: thanks } : { at: 'code', email: sent.email ?? address });
  };

  switch (step.at) {
    case 'opening':
      return <Stack sx={{ alignItems: 'center', py: 6 }}><CircularProgress aria-label="Loading the survey" /></Stack>;
    case 'failed':
      return (
        <>
          <SurveyIntro title={page.title} description={page.description} cover={page.cover} />
          <Alert severity="error" sx={{ mt: 2 }} action={<Button color="inherit" size="small" onClick={() => void begin(visits.read(token))}>Try again</Button>}>{step.message}</Alert>
        </>
      );
    case 'done':
      return (
        <>
          <SurveyIntro title={page.title} description="" />
          <Alert severity="success" sx={{ mt: 2, whiteSpace: 'pre-line' }}>{step.note}</Alert>
          <Button color="inherit" sx={{ mt: 2 }} onClick={() => void begin('')}>Answer once more</Button>
        </>
      );
    case 'answers':
      return (
        <>
          <SurveyIntro title={page.title} description={page.description} cover={page.cover} />
          <Typography variant="body2" color="text.secondary" sx={{ mt: 1 }}>
            {page.mode === 'verified' ? 'At the end we ask for your email address and send a code to it.' : 'We do not ask who you are.'}
          </Typography>
          <Box sx={{ mt: 3 }}>
            <SurveyStepper
              sections={toSections(page.sections)}
              answers={answers}
              onChange={typed}
              submitLabel={page.mode === 'verified' ? 'Continue' : undefined}
              onSubmit={() => (page.mode === 'verified' ? setStep({ at: 'email' }) : finish(''))}
            />
          </Box>
        </>
      );
    case 'email':
      return (
        <>
          <SurveyIntro title={page.title} description="" />
          <EmailStep email={email} onSend={(address) => { setEmail(address); return finish(address); }} onBack={() => setStep({ at: 'answers' })} />
        </>
      );
    default:
      return (
        <>
          <SurveyIntro title={page.title} description="" />
          <CodeStep
            email={step.email}
            onCode={async (code) => {
              const sent = await act<Sent>(token, { action: 'verify', visit: visit.current, code });
              setStep({ at: 'done', note: sent.copied === false ? `${thanks}\nWe could not email your copy.` : thanks });
            }}
            onAgain={() => act(token, { action: 'resend', visit: visit.current })}
            onBack={() => setStep({ at: 'email' })}
          />
        </>
      );
  }
}
