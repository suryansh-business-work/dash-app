/** One contest on its public page: entering with an address and a code, answering one question after the other, and how it went. */
import { ApiError, asError, Form, FormCheckbox, FormSubmit, FormText, formatDateTime, request, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Rating from '@mui/material/Rating';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { Loading, plural, Problem, Status } from '../../common.tsx';
import { KINDS } from '../api.ts';
import { Counts } from '../Counts.tsx';
import { codeSchema, enterSchema } from '../schemas.ts';
import { answer, confirmCode, enter, keepToken, mine, tokenOf, viewPath, type Given, type PublicContest, type View } from './api.ts';
import { Block, Places, Result, Rewards } from './parts.tsx';

export function PlayPage({ org, id }: Readonly<{ org: string; id: string }>) {
  const [view, setView] = useState<View | null>(null);
  const [problem, setProblem] = useState<Error | null>(null);
  const load = useCallback(async () => {
    setProblem(null);
    const token = tokenOf(org, id);
    try {
      if (token) {
        try {
          return setView(await mine(org, id, token));
        } catch (e) {
          if (!(e instanceof ApiError && e.status === 403)) throw e;
          keepToken(org, id, null);
        }
      }
      setView(await request<View>(viewPath(org, id)));
    } catch (e) {
      setProblem(asError(e));
    }
  }, [org, id]);
  useEffect(() => void load(), [load]);
  if (!view) return problem ? <Problem error={problem} retry={() => void load()} /> : <Loading />;

  const { contest: c, entry } = view;
  const votes = c.winner === 'options';
  const live = c.state === 'live';
  return (
    <>
      <Box>
        <Typography variant="h4" component="h1" sx={{ overflowWrap: 'anywhere' }}>{c.name}</Typography>
        <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap', my: 1 }}>
          <Status value={c.state} />
          <Typography color="text.secondary">{KINDS[c.kind]} by {view.org}</Typography>
        </Stack>
        {c.about && <Typography sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{c.about}</Typography>}
      </Box>
      {problem && <Problem error={problem} />}
      {c.state === 'scheduled' && <Alert severity="info">It opens {formatDateTime(c.startsAt!)}. Come back then.</Alert>}
      {c.state === 'paused' && <Alert severity="info">It is paused right now. Come back later.</Alert>}
      {c.state === 'ended' && !view.published && <Alert severity="info">It is over.{c.winner !== 'none' && ' The winners are published here.'}</Alert>}
      {live && c.endsAt && <Typography variant="body2">It closes {formatDateTime(c.endsAt)}.</Typography>}
      {view.published && <Result result={view.published} votes={votes} />}

      {live && !entry && <Entering org={org} contest={c} onIn={(token) => { keepToken(org, id, token); void load(); }} />}
      {entry?.out && <Alert severity="warning">You were taken out of this contest. Ask {view.org} if you think that is wrong.</Alert>}
      {entry && !entry.out && (
        <Playing
          view={view}
          live={live}
          say={async (question, said) => {
            try {
              setProblem(null);
              setView(await answer(org, id, tokenOf(org, id)!, question, said));
              return true;
            } catch (e) {
              setProblem(asError(e));
              return false;
            }
          }}
        />
      )}
      {!entry && view.figures.map((f) => <Block key={f.question} title={f.text}><Counts figure={f} stars={c.kind === 'rating' ? c.scale : 0} /></Block>)}
      {view.best.length > 0 && !view.published && <Block title="The best so far"><Places rows={view.best} /></Block>}
      <Rewards rewards={c.rewards} />
      {c.rules && <Block title="Rules"><Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{c.rules}</Typography></Block>}
    </>
  );
}

function Entering({ org, contest: c, onIn }: Readonly<{ org: string; contest: PublicContest; onIn: (token: string) => void }>) {
  const [sentTo, setSentTo] = useState<string | null>(null);
  const form = useSchemaForm(enterSchema, {
    defaultValues: { name: '', email: '', shown: '', consent: false, news: false, website: '' },
    onSubmit: async (v) => {
      const { token } = await enter(org, c.id, v);
      if (token) onIn(token);
      else setSentTo(v.email);
    },
  });
  if (sentTo) return <Code org={org} id={c.id} email={sentTo} onIn={onIn} onBack={() => setSentTo(null)} />;
  return (
    <Block title="Take part">
      <Form form={form} label="Take part">
        <FormText name="name" label="Your name" autoComplete="name" />
        <FormText name="email" label="Your email address" type="email" autoComplete="email" hint={c.checkEmail ? 'We send a code to it. Each address takes part once.' : 'Each address takes part once.'} />
        <FormText name="shown" label="Name others see (optional)" hint="Empty: your initials. Nobody else sees your name or address." />
        <FormCheckbox name="consent" label={c.consent} />
        {c.news && <FormCheckbox name="news" label={c.news} />}
        <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}><FormText name="website" label="Leave this empty" autoComplete="off" slotProps={{ htmlInput: { tabIndex: -1 } }} /></Box>
        <div><FormSubmit busyLabel="Sending…">{c.asks > 0 ? 'Start' : 'Enter'}</FormSubmit></div>
      </Form>
    </Block>
  );
}

function Code({ org, id, email, onIn, onBack }: Readonly<{ org: string; id: string; email: string; onIn: (token: string) => void; onBack: () => void }>) {
  const form = useSchemaForm(codeSchema, {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => onIn((await confirmCode(org, id, email, code)).token),
  });
  return (
    <Block title="Check your email">
      <Typography sx={{ overflowWrap: 'anywhere' }}>We sent a code to {email}. It works for 15 minutes.</Typography>
      <Form form={form} label="Check your email">
        <FormText name="code" label="Code" autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 6 } }} />
        <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
          <FormSubmit busyLabel="Checking…">Go on</FormSubmit>
          <Button color="inherit" onClick={onBack}>Change the address or get a new code</Button>
        </Stack>
      </Form>
    </Block>
  );
}

type Say = (question: string, said: { pick: string; stars: Record<string, number> }) => Promise<boolean>;

function Playing({ view, live, say }: Readonly<{ view: View; live: boolean; say: Say }>) {
  const { contest: c, figures, place } = view;
  const entry = view.entry!;
  const questions = c.questions ?? [];
  // What was answered last stays in sight until somebody goes on.
  const [looking, setLooking] = useState<string | null>(null);
  const open = questions.find((q) => !(q.id in entry.answers));
  const shown = questions.find((q) => q.id === looking) ?? (live ? open : undefined);
  const figure = (id: string) => figures.find((f) => f.question === id);
  const stars = c.kind === 'rating' ? c.scale : 0;

  if (shown) {
    const given = entry.answers[shown.id];
    const counts = given && figure(shown.id);
    return (
      <Block title={questions.length > 1 ? `Question ${questions.indexOf(shown) + 1} of ${questions.length}` : 'Your answer'}>
        <Question key={shown.id} question={shown} stars={stars} given={given} say={async (said) => { if (await say(shown.id, said)) setLooking(shown.id); }} />
        {counts && <Counts figure={counts} stars={stars} mine={given.pick} />}
        {given && <div><Button variant="contained" onClick={() => setLooking(null)}>{open ? 'Next question' : 'Finish'}</Button></div>}
      </Block>
    );
  }
  return (
    <>
      {entry.done && (
        <Block title="You are in">
          <Typography role="status">{c.thanks || 'Thank you for taking part.'}</Typography>
          {entry.score !== null && <Typography>You have {formatPoints(entry.score)} of {entry.most}.</Typography>}
          {place && <Typography>Place {place.rank} of {place.of} so far.</Typography>}
        </Block>
      )}
      {questions.filter((q) => q.id in entry.answers).map((q) => {
        const counts = figure(q.id);
        return (
          <Block key={q.id} title={q.text}>
            {!counts && <Typography>{saidText(q.options, entry.answers[q.id]!)}</Typography>}
            {counts && <Counts figure={counts} stars={stars} mine={entry.answers[q.id]!.pick} />}
            <Verdict options={q.options} given={entry.answers[q.id]!} />
          </Block>
        );
      })}
    </>
  );
}

const formatPoints = (n: number) => plural(n, 'point', 'points');
type Options = PublicContest['questions'] extends Array<infer Q> | null ? Q extends { options: infer O } ? O : never : never;
const saidText = (options: Options, given: Given) =>
  (given.pick ? `You picked: ${options.find((o) => o.id === given.pick)?.text}` : options.map((o) => `${o.text}: ${given.stars[o.id]}`).join(', '));

/** Right or wrong, once the server says it. */
function Verdict({ options, given }: Readonly<{ options: Options; given: Given }>) {
  if (given.right === undefined) return null;
  return (
    <Alert severity={given.right ? 'success' : 'error'} role="status">
      {given.right ? `Right. ${formatPoints(given.points!)}.` : `Not right. The answer is: ${options.find((o) => o.id === given.correct)?.text}.`} {given.explain}
    </Alert>
  );
}

function Question({ question: q, stars, given, say }: Readonly<{
  question: { text: string; options: Options }; stars: number; given?: Given; say: (said: { pick: string; stars: Record<string, number> }) => Promise<void>;
}>) {
  const [pick, setPick] = useState('');
  const [rated, setRated] = useState<Record<string, number>>({});
  const [busy, setBusy] = useState(false);
  if (given) {
    return (
      <>
        <Typography sx={{ fontWeight: 650 }}>{q.text}</Typography>
        <Typography>{saidText(q.options, given)}</Typography>
        <Verdict options={q.options} given={given} />
      </>
    );
  }
  const ready = stars ? q.options.every((o) => rated[o.id]) : pick !== '';
  const send = async () => {
    setBusy(true);
    await say({ pick, stars: rated });
    setBusy(false);
  };
  return (
    <>
      <Typography sx={{ fontWeight: 650, overflowWrap: 'anywhere' }}>{q.text}</Typography>
      {stars > 0 && q.options.map((o) => (
        <Box key={o.id}>
          {o.image && <Picture src={o.image} />}
          <Typography id={`option-${o.id}`}>{o.text}</Typography>
          <Rating aria-labelledby={`option-${o.id}`} name={o.id} max={stars} value={rated[o.id] ?? null} onChange={(_, n) => setRated((r) => ({ ...r, [o.id]: n ?? r[o.id]! }))} sx={{ flexWrap: 'wrap', '& .MuiRating-icon': { p: '10px' } }} />
        </Box>
      ))}
      {stars === 0 && (
        <Stack spacing={1} role="radiogroup" aria-label={q.text}>
          {q.options.map((o) => (
            <ButtonBase
              key={o.id} role="radio" aria-checked={pick === o.id} disabled={busy} onClick={() => setPick(o.id)}
              sx={{ minHeight: 48, px: 2, py: 1, gap: 2, justifyContent: 'flex-start', textAlign: 'left', border: 2, borderColor: pick === o.id ? 'primary.main' : 'divider', borderRadius: 1, '&:focus-visible': { outline: '2px solid', outlineColor: 'primary.main', outlineOffset: 2 } }}
            >
              {o.image && <Picture src={o.image} />}
              <Typography component="span" sx={{ overflowWrap: 'anywhere', fontWeight: pick === o.id ? 650 : undefined }}>{o.text}</Typography>
            </ButtonBase>
          ))}
        </Stack>
      )}
      <Typography variant="body2" color="text.secondary">An answer cannot be changed.</Typography>
      <div><Button variant="contained" disabled={!ready || busy} onClick={() => void send()}>Answer</Button></div>
    </>
  );
}

const Picture = ({ src }: Readonly<{ src: string }>) => <Box component="img" src={src} alt="" loading="lazy" referrerPolicy="no-referrer" sx={{ width: 96, height: 72, objectFit: 'cover', borderRadius: 1, flex: 'none' }} />;
