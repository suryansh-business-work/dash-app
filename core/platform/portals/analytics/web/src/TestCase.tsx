import { CodeBlock, notifyError, notifySuccess } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { SessionAnswer } from './api.ts';
import { stepsText, testCaseOf, type Sure } from './testCase.ts';

const NOTES: Record<Sure, string> = { exact: '', words: 'found by its words only', unknown: 'has to be filled in' };

const copy = (text: string, done: string) => navigator.clipboard.writeText(text).then(() => notifySuccess(done), () => notifyError('It could not be copied. Select the text instead.'));

/** How to repeat a visit: its steps, how exact they are and a draft of an automated test. */
export function TestCase({ visit }: Readonly<{ visit: SessionAnswer }>) {
  const made = testCaseOf(visit.session, visit.events);
  if (made.steps.length === 0) return <Typography variant="body2" color="text.secondary">This visit has no steps to repeat.</Typography>;
  return (
    <Stack spacing={2}>
      <Typography variant="body2">
        <b>{made.exact}% exact.</b> {made.problem ? 'The steps end at the last problem of the visit.' : 'Nothing went wrong in this visit: these are all its steps.'} What a person typed is never recorded.
      </Typography>
      <Box component="ol" aria-label="Steps to repeat" sx={{ m: 0, pl: 3 }}>
        {made.steps.map((s, i) => (
          <Typography component="li" variant="body2" key={i}>{s.text}{NOTES[s.sure] && <Typography component="span" variant="caption" color="text.secondary"> ({NOTES[s.sure]})</Typography>}</Typography>
        ))}
      </Box>
      {made.script ? <CodeBlock label="Draft test (Playwright)" text={made.script} /> : <Typography variant="body2" color="text.secondary">A draft test is made for visits to a website only.</Typography>}
      <Stack direction="row" spacing={1}>
        <Button size="small" color="inherit" onClick={() => void copy(stepsText(made), 'The steps are copied.')}>Copy the steps</Button>
        {made.script && <Button size="small" color="inherit" onClick={() => void copy(made.script!, 'The draft test is copied.')}>Copy the test</Button>}
      </Stack>
    </Stack>
  );
}
