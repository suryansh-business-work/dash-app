/** The form of a contest, and of a template to start contests from. */
import { FormDateTime, FormDialog, FormNumber, FormRows, FormSelect, FormSwitch, FormText, useApi, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { choices, instant, localInput } from '../common.tsx';
import {
  inputOf, KINDS, newChoice, newContest, newQuestion, newReward, RESULTS, REVEAL, saveContest, saveTemplate, templatesPath, TIES, WINS,
  type Contest, type ContestInput, type Question, type Reward, type Template,
} from './api.ts';
import { asksByLine, contestSchema, linesOf } from './schemas.ts';
import { STARTS } from './starts.ts';

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };
const heading = (title: string, about?: string) => (
  <Box>
    <Typography variant="subtitle2" component="h3">{title}</Typography>
    {about && <Typography variant="body2" color="text.secondary">{about}</Typography>}
  </Box>
);

type Asked = Omit<Question, 'correct' | 'points'> & { lines: string; correct: string; points: string };
const asked = (q: Question): Asked => ({ ...q, lines: q.options.map((o) => o.text).filter(Boolean).join('\n'), correct: String(q.correct), points: String(q.points || 10) });

/** A contest as the form holds it: days of this clock, options as lines, numbers as text. */
const typed = (c: ContestInput, template: string | null) => ({
  ...inputOf(c), template, startsAt: localInput(c.startsAt), endsAt: localInput(c.endsAt), questions: c.questions.map(asked), scale: String(c.scale),
  winners: String(c.winners), drawFrom: String(c.drawFrom), maxEntries: String(c.maxEntries), rewards: c.rewards.map((r) => ({ ...r, from: String(r.from), to: String(r.to) })),
});

/** What the form holds as the server takes it; options keep their ids. */
function sent({ template, questions, ...v }: Record<string, unknown> & { template: string | null; kind: string; startsAt: string; endsAt: string; questions: unknown }): ContestInput {
  const all = questions as Array<Question & { lines: string }>;
  return {
    ...(v as unknown as ContestInput), startsAt: instant(v.startsAt), endsAt: instant(v.endsAt),
    questions: v.kind === 'draw' ? [] : all.map(({ lines, ...q }) => ({ ...q, options: asksByLine(v.kind) ? linesOf(lines).map((text, n) => ({ ...newChoice(), ...q.options[n], text })) : q.options })),
  };
}

type Props = Readonly<{
  /** The contest to change; null makes one. */
  contest?: Contest | null;
  /** What a new one starts with; needed when there is no contest or template. */
  start?: ContestInput;
  /** Edits a template instead; without an id a new one. */
  template?: Template;
  onClose: () => void;
  onDone: (made: Contest | null) => void;
}>;

export function ContestDialog({ contest = null, start, template, onClose, onDone }: Props) {
  const { org } = usePortal();
  const first = contest ?? template?.contest ?? start!;
  const form = useSchemaForm(contestSchema, {
    defaultValues: typed(first, template ? template.name : null),
    onSubmit: async (v) => {
      const input = sent(v);
      if (!template) return onDone(await saveContest(org.slug, contest, input));
      await saveTemplate(org.slug, template.id, v.template!, input);
      onDone(null);
    },
  });
  const own = useApi<{ items: Template[] }>(contest || template ? null : templatesPath(org.slug));
  const [from, setFrom] = useState('');
  const c = form.watch();
  const locked = Boolean(contest?.entries);
  const wins = WINS[c.kind]!;
  const someone = c.winner !== 'none';
  const begin = (value: string) => {
    setFrom(value);
    const kept = own.data?.items.find((t) => t.id === value)?.contest;
    form.reset(typed(kept ?? STARTS[value]?.contest() ?? newContest(), null));
  };
  let title = 'New contest';
  if (contest) title = `Edit ${contest.name}`;
  if (template) title = template.id ? `Edit ${template.name}` : 'New template';

  return (
    <FormDialog
      title={title}
      description={template ? 'New contests can start from it. Dates are left out.' : 'It starts as a draft. Nobody sees it until it is opened.'}
      maxWidth="md"
      onClose={onClose}
      form={form}
    >
      {!contest && !template && (
        <TextField select label="Start from" value={from} helperText={STARTS[from]?.about ?? 'Pick one that is ready, one of your templates, or begin with nothing'} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }} onChange={(e) => begin(e.target.value)}>
          <MenuItem value="">Nothing</MenuItem>
          {Object.entries(STARTS).map(([value, s]) => <MenuItem key={value} value={value}>{s.label}</MenuItem>)}
          {own.data?.items.map((t) => <MenuItem key={t.id} value={t.id}>{t.name} (your template)</MenuItem>)}
        </TextField>
      )}
      {template && <FormText name="template" label="Name of the template" />}
      <FormText name="name" label="Name" hint="People see it at the top of the page" />
      <FormSelect name="kind" label="What it is" options={choices(KINDS)} disabled={locked} onChange={(kind) => form.reset({ ...typed({ ...newContest(kind), name: c.name, about: c.about, rules: c.rules }, c.template), startsAt: c.startsAt, endsAt: c.endsAt })} />

      {locked && <Alert severity="info">People have taken part, so the questions and how somebody wins stay as they are. Copy the contest to change them.</Alert>}
      {!locked && c.kind !== 'draw' && <Questions kind={c.kind} questions={c.questions} />}
      {!locked && c.kind === 'rating' && <FormNumber name="scale" label="Most stars" hint="From 2 to 10" />}

      <MoreFields title={t('About')}>
        <FormText name="about" label="About" multiline minRows={2} />
      </MoreFields>
      <MoreFields title={t('Who wins')}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            {!locked && <FormSelect name="winner" label="How somebody wins" options={choices(wins)} />}
            {someone && <FormNumber name="winners" label="Places that win" hint="From 1 to 100" />}
            {!locked && c.winner === 'score' && <FormSelect name="tie" label="Equal points" options={choices(TIES)} />}
            {!locked && c.winner === 'draw' && c.kind === 'quiz' && <FormNumber name="drawFrom" label="Percent of the points to be in the draw" hint="0: everybody who answered all questions" />}
          </Box>
          {someone && (
            <FormRows<Reward> name="rewards" label="Reward" newRow={newReward} addLabel="Add a reward">
              {(nameOf) => (
                <Stack spacing={2}>
                  <Box sx={two}>
                    <FormNumber name={nameOf('from')} label="From place" />
                    <FormNumber name={nameOf('to')} label="To place" />
                  </Box>
                  <FormText name={nameOf('title')} label="Reward" hint="A voucher, a product, a visit" />
                  <FormText name={nameOf('about')} label="More about it" multiline />
                </Stack>
              )}
            </FormRows>
          )}
        </Stack>
      </MoreFields>
      <MoreFields title={t('Dates and limits')}>
        <Box sx={two}>
          {!template && <FormDateTime name="startsAt" label="Opens" hint="Empty: as soon as it is started" />}
          {!template && <FormDateTime name="endsAt" label="Closes" hint="Empty: when somebody ends it" />}
          <FormNumber name="maxEntries" label="Most people who can enter" hint="0: no limit" />
        </Box>
      </MoreFields>
      <MoreFields title={t('What people see')}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            <FormSelect name="results" label="Counts and best places" options={choices(RESULTS)} />
            {c.kind === 'quiz' && <FormSelect name="reveal" label="Right answers" options={choices(REVEAL)} />}
          </Box>
          <FormText name="thanks" label="Thanks" hint="Shown to who is done" />
          <FormSwitch name="listed" label="Show it on the public list of contests" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Taking part')} description={t('Everybody gives a name and an email address. Others only see the name they pick, or their initials.')}>
        <Stack spacing={2.5}>
          <FormText name="rules" label="Rules" hint="Who may enter, how winners are found and how prizes are handed over" multiline minRows={3} />
          <FormText name="consent" label="What people agree to" hint="They tick it themselves; it is kept with their entry" multiline />
          <FormText name="news" label="Ask to send news (optional)" hint="A second tick nobody has to set. Who does becomes a contact" multiline />
          <FormSwitch name="checkEmail" label="Confirm each address with a code" hint="Without it somebody can take part again with another address" />
          {['score', 'draw'].includes(c.winner) && <FormSwitch name="tellWinners" label="Tell the winners by email when they are published" />}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function Questions({ kind, questions }: Readonly<{ kind: string; questions: Asked[] }>) {
  const quiz = kind === 'quiz';
  const many = asksByLine(kind);
  return (
    <>
      {heading(many ? 'Questions' : 'What people judge', quiz ? 'The right answers never leave the server before somebody has answered.' : undefined)}
      <FormRows<Asked> name="questions" label="Question" newRow={() => asked(newQuestion())} min={1} max={({ quiz: 50, poll: 20 })[kind] ?? 1} addLabel="Add a question" reorderable={many}>
        {(nameOf, index) => (
          <Stack spacing={2}>
            <FormText name={nameOf('text')} label="Question" />
            {many ? (
              <FormText name={nameOf('lines')} label="Options" hint="One per line" multiline minRows={3} />
            ) : (
              <FormRows name={nameOf('options')} label="Option" newRow={newChoice} min={1} max={50} addLabel="Add an option">
                {(option) => (
                  <Box sx={two}>
                    <FormText name={option('text')} label="Name" />
                    <FormText name={option('image')} label="Picture address" hint="https://…" />
                  </Box>
                )}
              </FormRows>
            )}
            {quiz && (
              <>
                <Box sx={two}>
                  <FormSelect name={nameOf('correct')} label="Right answer" options={linesOf(questions[index]!.lines).map((label, n) => ({ value: String(n), label }))} />
                  <FormNumber name={nameOf('points')} label="Points" hint="From 1 to 1,000" />
                </Box>
                <FormText name={nameOf('explain')} label="Explanation" hint="Shown with the right answer" multiline />
              </>
            )}
          </Stack>
        )}
      </FormRows>
    </>
  );
}
