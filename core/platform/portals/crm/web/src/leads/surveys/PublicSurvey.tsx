/**
 * The public survey page (`/s/:token`, no sign-in): the organization's logo and name, the survey as a stepper (one
 * step per section; text, long text, single and multiple choice; "Please answer <label>"; Back / Next / Submit) and
 * a thank-you state. An unknown or revoked link says "This survey link is invalid or has been revoked."; an answered
 * one says it was already submitted. A link for everybody goes on in `OpenSurvey`.
 */
import { ColorModeProvider, errorMessage, request, SurveyStepper, type SurveyAnswers } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import CircularProgress from '@mui/material/CircularProgress';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import { useEffect, useState } from 'react';
import type { StepperSection, SurveyFrame } from '../detail/tabsApi.ts';
import type { OpenPage } from './openApi.ts';
import { OpenSurvey } from './OpenSurvey.tsx';
import { Brand, SurveyIntro, Thanks, toSections, type PublicOrg } from './publicParts.tsx';

/** The engine's name of the page behind a link for everybody. */
const OPEN = 'open-survey';

type Page = { kind: string; org: PublicOrg; page: { title: string; description: string; cover?: string; sections: StepperSection[]; submitted: boolean } & SurveyFrame };
type State =
  | { at: 'loading' }
  | { at: 'invalid'; message: string; org?: Page['org'] }
  | { at: 'done'; org: Page['org']; title: string; already: boolean; frame: SurveyFrame }
  | { at: 'everybody'; org: PublicOrg; page: OpenPage }
  | { at: 'open'; data: Page };

export const INVALID = 'This survey link is invalid or has been revoked.';

const isOpen = (d: { kind: string; page: object }): d is { kind: typeof OPEN; org: PublicOrg; page: OpenPage } => d.kind === OPEN;

/** The token of a `/s/<token>` path, or null. */
export function surveyToken(pathname: string): string | null {
  const m = /^\/s\/([A-Za-z0-9_-]+)\/?$/.exec(pathname);
  return m ? m[1]! : null;
}

export function PublicSurveyPage({ token }: Readonly<{ token: string }>) {
  const [state, setState] = useState<State>({ at: 'loading' });
  const [answers, setAnswers] = useState<SurveyAnswers>({});
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const path = `/api/t/${encodeURIComponent(token)}`;

  useEffect(() => {
    let live = true;
    request<Page | { kind: typeof OPEN; org: PublicOrg; page: OpenPage }>(path)
      .then((d) => {
        if (!live) return;
        if (isOpen(d)) setState({ at: 'everybody', org: d.org, page: d.page });
        else if (d.page.submitted) setState({ at: 'done', org: d.org, title: d.page.title, already: true, frame: d.page });
        else setState({ at: 'open', data: d });
      })
      .catch((e: unknown) => {
        if (!live) return;
        const body = (e as { body?: { status?: string; org?: Page['org'] } }).body;
        if (body?.status === 'used' && body.org) setState({ at: 'done', org: body.org, title: '', already: true, frame: {} });
        else setState({ at: 'invalid', message: INVALID, org: body?.org });
      });
    return () => { live = false; };
  }, [path]);

  return (
    <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2 }}>
      <Paper variant="outlined" sx={{ maxWidth: 720, mx: 'auto', p: { xs: 2, sm: 4 } }} component="main">
        {state.at === 'loading' && <Stack sx={{ alignItems: 'center', py: 6 }}><CircularProgress aria-label="Loading the survey" /></Stack>}
        {state.at === 'invalid' && (
          <>
            {state.org && <Brand org={state.org} />}
            <Alert severity="error">{state.message}</Alert>
          </>
        )}
        {state.at === 'done' && (
          <>
            <Brand org={state.org} />
            <Thanks title={state.title} frame={state.frame} note={state.already ? 'This survey has already been submitted. Thank you!' : 'Thank you! Your answers were sent.'} />
          </>
        )}
        {state.at === 'everybody' && (
          <>
            <Brand org={state.org} />
            <OpenSurvey token={token} page={state.page} />
          </>
        )}
        {state.at === 'open' && (
          <>
            <Brand org={state.data.org} />
            <SurveyIntro title={state.data.page.title} description={state.data.page.description} cover={state.data.page.cover} />
            <Box sx={{ mt: 3 }}>
              <SurveyStepper
                sections={toSections(state.data.page.sections)}
                answers={answers}
                progress={state.data.page.progress}
                onChange={setAnswers}
                disabled={busy}
                onSubmit={async (a) => {
                  setBusy(true);
                  setProblem(null);
                  try {
                    await request(path, { method: 'POST', body: { answers: a } });
                    setState({ at: 'done', org: state.data.org, title: state.data.page.title, already: false, frame: state.data.page });
                  } catch (e) {
                    setProblem(errorMessage(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              />
            </Box>
            {problem && <Alert severity="error" sx={{ mt: 2 }}>{problem}</Alert>}
          </>
        )}
      </Paper>
    </Box>
  );
}

/** The page with the dashapp theme (light or dark, as the visitor's system prefers). */
export function PublicSurvey({ token }: Readonly<{ token: string }>) {
  return (
    <ColorModeProvider>
      <PublicSurveyPage token={token} />
    </ColorModeProvider>
  );
}
