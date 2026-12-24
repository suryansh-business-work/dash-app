/**
 * `/apply/<organization>`, open to anyone: prove the address with a code, then send the application or read what became
 * of it. Nothing says whether an address is known before its own code was typed.
 */
import { ApiError, Card, errorMessage, Form, FormCheckbox, FormDate, formatDateTime, FormSelect, FormSubmit, FormText, KeyValues, Loading, notifyError, notifySuccess, t, useApi, useConfirm, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState } from 'react';
import { call, keepKey, readKey, sendFile, type ApplyPage, type Case, type Draft, type Mine, type PhoneProof, type Question, type SentFile } from './api.ts';
import { Agreements, Signed } from './Agreements.tsx';
import { Frame, FormFiles, Head, ReplyForm, RobotTrap, State, Thread } from './common.tsx';
import { PhoneCode } from './Phone.tsx';
import { applicationSchema, codeSchema, emailSchema } from './schemas.ts';

export function Apply({ org }: Readonly<{ org: string }>) {
  return <Frame><Visitor org={org} /></Frame>;
}

function Visitor({ org }: Readonly<{ org: string }>) {
  const path = `/api/apply/${encodeURIComponent(org)}`;
  const { data: page, error, reload } = useApi<ApplyPage>(path);
  const [key, setKey] = useState(() => readKey(org));
  const enter = useCallback((next: string | null) => {
    keepKey(org, next);
    setKey(next);
  }, [org]);
  const leave = useCallback(() => enter(null), [enter]);
  if (!page) {
    if (!error) return <Loading />;
    const gone = error instanceof ApiError && error.status < 500;
    return <Alert severity="info">{gone ? t('There is no page at this address.') : t('This page could not be opened. Please try again in a moment.')}</Alert>;
  }
  return (
    <>
      <Head org={page.org} logo={page.logo} title={page.title} intro={page.intro} />
      {!page.open && <Alert severity="info">{t('Applications are closed at the moment. If you applied before, you can still see yours.')}</Alert>}
      {key ? <Own path={path} page={page} keyed={key} onLeave={leave} onStale={reload} /> : <Proof path={path} onKey={enter} />}
    </>
  );
}

/** The address, then the code that was sent there. */
function Proof({ path, onKey }: Readonly<{ path: string; onKey: (key: string) => void }>) {
  const [sent, setSent] = useState<{ ticket: string; minutes: number; email: string } | null>(null);
  const ask = useSchemaForm(emailSchema, {
    defaultValues: { email: '', website: '' },
    onSubmit: async (v) => setSent({ ...(await call<{ ticket: string; minutes: number }>(`${path}/code`, { method: 'POST', body: v })), email: v.email }),
  });
  const typed = useSchemaForm(codeSchema, {
    defaultValues: { code: '' },
    onSubmit: async ({ code }) => onKey((await call<{ key: string }>(`${path}/key`, { method: 'POST', body: { ticket: sent!.ticket, code } })).key),
  });
  if (!sent) {
    return (
      <Card title={t('Start with your email')}>
        <Form form={ask}>
          <Typography variant="body2">{t('We send you a code to make sure the address is yours. With the same address you can come back later.')}</Typography>
          <FormText name="email" label={t('Your email')} type="email" autoComplete="email" required />
          <RobotTrap form={ask} />
          <FormSubmit busyLabel={t('Sending…')} sx={{ alignSelf: 'flex-start' }}>{t('Send me a code')}</FormSubmit>
        </Form>
      </Card>
    );
  }
  return (
    <Card title={t('Type the code')}>
      <Form form={typed}>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t('We sent a code to {{email}}. It works for {{minutes}} minutes. Look in the spam folder too.', { email: sent.email, minutes: String(sent.minutes) })}</Typography>
        <FormText name="code" label={t('Code')} required autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric', maxLength: 12 } }} sx={{ maxWidth: 240 }} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          <FormSubmit busyLabel={t('Checking…')}>{t('Go on')}</FormSubmit>
          <Button color="inherit" onClick={() => { setSent(null); typed.reset(); }}>{t('Use another address')}</Button>
        </Stack>
      </Form>
    </Card>
  );
}

type Keyed = Readonly<{ path: string; page: ApplyPage; keyed: string }>;

/** What the holder of the key sees: the form, or the application they sent. */
function Own({ path, page, keyed, onLeave, onStale }: Keyed & { onLeave: () => void; onStale: () => void }) {
  const [mine, setMine] = useState<Mine | null>(null);
  const [problem, setProblem] = useState('');
  const [again, setAgain] = useState(false);
  const load = useCallback(() => {
    call<Mine>(`${path}/mine`, { key: keyed }).then((m) => { setMine(m); setAgain(false); }, (e: unknown) => {
      // The key ended, or is of another day: start again with a code.
      if (e instanceof ApiError && e.status === 403) onLeave();
      else setProblem(errorMessage(e));
    });
  }, [path, keyed, onLeave]);
  useEffect(load, [load]);
  if (problem) return <Alert severity="error" action={<Button color="inherit" onClick={() => { setProblem(''); load(); }}>{t('Try again')}</Button>}>{problem}</Alert>;
  if (!mine) return <Loading />;
  const write = !mine.blocked && (again || !mine.case);
  return (
    <>
      {mine.case && !write && <Sent path={path} page={page} keyed={keyed} mine={mine} one={mine.case} onChange={load} onAgain={() => setAgain(true)} />}
      {write && <Application key={mine.draft?.savedAt} path={path} page={page} keyed={keyed} email={mine.email} draft={mine.draft} days={mine.draftDays} phone={mine.phone} onSent={load} onStale={onStale} />}
      <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, alignItems: 'center' }}>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{t('You are here as {{email}}.', { email: mine.email })}</Typography>
        <Button color="inherit" onClick={onLeave}>{t('Use another address')}</Button>
      </Stack>
    </>
  );
}

function Sent({ path, page, keyed, mine, one, onChange, onAgain }: Keyed & { mine: Mine; one: Case; onChange: () => void; onAgain: () => void }) {
  const confirm = useConfirm();
  const running = ['open', 'in-review', 'waiting'].includes(one.status);
  const back = async () => {
    if (!(await confirm({ title: t('Take the application back?'), message: t('Nobody will read it any more. You can send a new one later.'), confirmLabel: t('Take it back'), destructive: true }))) return;
    await call(`${path}/mine/withdraw`, { method: 'POST', key: keyed, body: {} }).then(onChange, (e: unknown) => notifyError(errorMessage(e)));
  };
  return (
    <Card title={t('Your application {{number}}', { number: one.number })} action={<State of={one.status} />}>
      <Stack spacing={2}>
        {one.status === 'approved' && (
          <Alert severity="success" action={mine.signIn ? <Button color="inherit" href="/partner">{t('Open my side')}</Button> : undefined}>
            {mine.signIn ? t('Welcome! Sign in with this address to see your side. No account yet? Choose “Create an account” there.') : t('Welcome! We will write to you about the next steps.')}
          </Alert>
        )}
        {one.status === 'declined' && mine.blocked && <Alert severity="info">{mine.blocked}</Alert>}
        <KeyValues items={[[t('Name'), one.name], [t('Company'), one.company], [t('Sent'), formatDateTime(one.createdAt)], [t('Files'), one.files.map((f) => f.name).join(', ')], ...(one.answers ?? []).map((a): [string, string] => [a.label, a.value])]} />
        <Signed all={mine.signed} />
        {one.thread.length > 0 && <Thread lines={one.thread} org={page.org} />}
        {running && (
          <>
            <ReplyForm files={{ maxMb: page.maxMb, maxFiles: page.maxFiles, send: (f) => sendFile(`${path}/files`, f, keyed) }} onSend={async (body) => { await call(`${path}/mine/reply`, { method: 'POST', key: keyed, body }); onChange(); }} />
            <Button color="error" onClick={() => void back()} sx={{ alignSelf: 'flex-start' }}>{t('Take the application back')}</Button>
          </>
        )}
        {!mine.blocked && <Button variant="outlined" color="inherit" onClick={onAgain} sx={{ alignSelf: 'flex-start' }}>{t('Apply again')}</Button>}
      </Stack>
    </Card>
  );
}

/** One question of the organization, as the input its kind needs. */
function Ask({ q }: Readonly<{ q: Question }>) {
  const props = { name: `answers.${q.key}`, label: q.label, required: q.required, hint: q.help || undefined };
  if (q.type === 'select') return <FormSelect {...props} options={q.options.map((o) => ({ value: o, label: o }))} />;
  if (q.type === 'date') return <FormDate {...props} />;
  if (q.type === 'longtext') return <FormText {...props} multiline minRows={3} />;
  return <FormText {...props} type={q.type === 'url' ? 'url' : undefined} slotProps={q.type === 'number' ? { htmlInput: { inputMode: 'decimal' } } : undefined} />;
}

function Application({ path, page, keyed, email, draft, days, phone, onSent, onStale }: Keyed & { email: string; draft: Draft | null; days: number; phone: PhoneProof | null; onSent: () => void; onStale: () => void }) {
  const confirm = useConfirm();
  const { kinds = [], questions = [], agreements = [], filesHint, consent } = page;
  const form = useSchemaForm(applicationSchema(questions, kinds.length > 0, agreements), {
    defaultValues: {
      kind: kinds.length === 1 ? kinds[0]!.value : '', name: '', company: '', phone: '', files: [] as SentFile[], consent: false, ...(agreements.length > 0 && { agreement: { name: '', hashes: [] as string[] } }), ...draft,
      answers: Object.fromEntries(questions.map((q) => [q.key, draft?.answers[q.key] ?? ''])) as Record<string, string>,
    },
    onSubmit: async (v) => {
      try {
        await call(`${path}/mine`, { method: 'POST', key: keyed, body: { ...v, files: v.files.map((f) => f.id) } });
      } catch (failed) {
        // The wording is another one now: show it, to be read again.
        if (failed instanceof ApiError && failed.fields['agreement.hashes']) {
          form.setValue('agreement.hashes', []);
          onStale();
        }
        throw failed;
      }
      onSent();
    },
  });
  const later = async () => {
    const { kind, name, company, phone, answers, files } = form.getValues();
    const body = { kind, name, company, phone, answers, files: files.map((f) => f.id) };
    await call(`${path}/mine/draft`, { method: 'PUT', key: keyed, body }).then(() => {
      notifySuccess(t('Saved. Come back with {{email}} within {{days}} days to go on. Files are kept for one day.', { email, days: String(days) }));
    }, (e: unknown) => notifyError(errorMessage(e)));
  };
  const empty = async () => {
    if (!(await confirm({ title: t('Delete what you saved?'), message: t('The form is empty again.'), confirmLabel: t('Delete it'), destructive: true }))) return;
    await call(`${path}/mine/draft`, { method: 'DELETE', key: keyed, body: {} }).then(onSent, (e: unknown) => notifyError(errorMessage(e)));
  };
  return (
    <Card title={t('Your application')}>
      <Form form={form} label={t('Your application')}>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{t('We answer to {{email}}.', { email })}</Typography>
        {draft && <Alert severity="info" action={<Button color="inherit" onClick={() => void empty()}>{t('Delete it')}</Button>}>{t('This is what you saved on {{when}}.', { when: formatDateTime(draft.savedAt) })}</Alert>}
        {kinds.length > 1 && <FormSelect name="kind" label={t('I apply as')} options={kinds} required />}
        <FormText name="name" label={t('Your name')} autoComplete="name" required />
        <FormText name="company" label={t('Company')} autoComplete="organization" />
        <FormText name="phone" label={t('Phone')} type="tel" autoComplete="tel" hint={t('With the country code, like +91 98765 43210')} />
        <PhoneCode path={`${path}/mine/phone`} keyed={keyed} start={phone} number={form.watch('phone')} />
        {questions.map((q) => <Ask key={q.key} q={q} />)}
        {filesHint && <FormFiles name="files" label={t('Add files')} hint={filesHint} maxMb={page.maxMb} maxFiles={page.maxFiles} send={(f) => sendFile(`${path}/files`, f, keyed)} />}
        {agreements.length > 0 && <Agreements all={agreements} />}
        <FormCheckbox name="consent" label={consent || t('You may keep what I send here to decide on my application.')} />
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
          <FormSubmit busyLabel={t('Sending…')}>{t('Send my application')}</FormSubmit>
          <Button variant="outlined" color="inherit" onClick={() => void later()}>{t('Save and go on later')}</Button>
        </Stack>
      </Form>
    </Card>
  );
}
