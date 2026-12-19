/**
 * Gigs a partner posts: their own list, the form, and who is interested. The Website portal has the board and decides:
 * each step here is a request, so a page says "sent" until the answer comes and then shows it by itself.
 */
import {
  Card, dates, Empty, errorMessage, Form, FormAutocomplete, FormDate, formatDate, formatDateTime, formatMoney, FormMoney, FormNumber, FormSelect, FormSubmit, FormText, KeyValues, Loading, msg,
  notifyError, notifySuccess, Problem, request, StatusChip, t, tn, useApi, useConfirm, useParam, useSchemaForm, useWatch, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState, type ReactNode } from 'react';
import type { Gig, GigDesk, Interested, Post } from './api.ts';
import { useAnswer } from './common.tsx';
import { gigSchema, reasonSchema } from './schemas.ts';

const STANDING: Record<string, [string, Tone]> = {
  new: [msg('Sent'), 'info'], correct: [msg('To correct'), 'bad'], review: [msg('Waits for a look'), 'info'], open: [msg('On the board'), 'good'], over: [msg('Over'), 'warn'],
  closed: [msg('Closed'), 'neutral'], rejected: [msg('Not accepted'), 'bad'],
};
const PER = { gig: msg('The whole gig'), day: msg('A day'), hour: msg('An hour') } as const;

/** Its last day is past: the board does not show it any more. */
const isOver = ({ status, gig }: Post) => status === 'open' && Boolean(gig.workEnd || gig.workStart) && (gig.workEnd || gig.workStart) < dates.todayKey();
function standing(p: Post): [string, Tone] {
  if (p.status === 'new' && p.ask?.state === 'refused') return STANDING.correct!;
  return STANDING[isOver(p) ? 'over' : p.status] ?? [p.status, 'neutral'];
}
const waits = (p: Post) => p.ask?.state === 'sent' || (p.status === 'new' && !p.ask) || p.interests.some((i) => i.contact === 'sent');
const interested = (p: Post) => tn(p.interests.length, '{{count}} person is interested', '{{count}} people are interested');

function Standing({ of }: Readonly<{ of: Post }>) {
  const [label, tone] = standing(of);
  return <StatusChip label={t(label)} tone={tone} />;
}

type Side = Readonly<{ path: string; email: string }>;

export function Gigs({ path, email }: Side) {
  const at = `${path}/gigs`;
  const [open, setOpen] = useParam('gig');
  const { data, error, reload } = useApi<GigDesk>(at);
  useAnswer(Boolean(data?.posts.some(waits)), data, reload);
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const back = () => setOpen(null);
  const show = (p: Post) => { reload(); setOpen(p.id); };
  if (open === 'new') return <Card title={t('Post a gig')}><Editor at={at} desk={data} post={null} onSent={show} onClose={back} /></Card>;
  const one = data.posts.find((p) => p.id === open);
  if (open) {
    return (
      <Stack spacing={2}>
        <Button color="inherit" onClick={back} sx={{ alignSelf: 'flex-start' }}>{t('All my gigs')}</Button>
        {one ? <One key={one.id} at={`${at}/${encodeURIComponent(one.id)}`} desk={data} post={one} email={email} onChange={reload} onGone={() => { back(); reload(); }} /> : <Empty>{t('This gig is not there any more.')}</Empty>}
      </Stack>
    );
  }
  return (
    <Stack spacing={3}>
      <Typography variant="body2">{data.review ? t('Post work you need people for. Someone looks at it before it goes on the board.') : t('Post work you need people for. It goes on the board at once.')}</Typography>
      {data.categories.length === 0
        ? <Alert severity="info">{t('You cannot post a gig yet: there are no kinds of work to choose from.')}</Alert>
        : <Button variant="contained" onClick={() => setOpen('new')} sx={{ alignSelf: 'flex-start' }}>{t('Post a gig')}</Button>}
      {data.posts.length === 0 && <Empty>{t('You have not posted a gig yet.')}</Empty>}
      <Stack component="ul" aria-label={t('My gigs')} spacing={2} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {data.posts.map((p) => (
          <Stack component="li" key={p.id} spacing={1} sx={{ p: 2, border: 1, borderColor: 'divider', borderRadius: 2, bgcolor: 'background.paper', overflowWrap: 'anywhere' }}>
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between' }}>
              <Button color="inherit" onClick={() => setOpen(p.id)} sx={{ ml: -1, px: 1, fontWeight: 600, textAlign: 'left', overflowWrap: 'anywhere' }}>{p.gig.title}</Button>
              <Standing of={p} />
            </Stack>
            <Typography variant="body2" color="text.secondary">{t('Posted {{when}}', { when: formatDateTime(p.madeAt) })}</Typography>
            <Typography variant="body2">{p.interests.length > 0 ? interested(p) : t('Nobody is interested yet')}</Typography>
            <News of={p} />
          </Stack>
        ))}
      </Stack>
    </Stack>
  );
}

/** Why it was refused, and what became of the last thing the person asked. */
function News({ of: { status, note, ask } }: Readonly<{ of: Post }>) {
  return (
    <Stack role="status" spacing={1} sx={{ '&:empty': { display: 'none' } }}>
      {status === 'rejected' && note && <Alert severity="warning">{t('Why it was not accepted: {{note}}', { note })}</Alert>}
      {ask?.state === 'sent' && <Alert severity="info">{t('We wait for the answer. It shows here by itself.')}</Alert>}
      {ask?.state === 'late' && <Alert severity="warning">{t('The answer takes longer than usual. It still shows here when it comes, and you can try again.')}</Alert>}
      {ask?.state === 'refused' && <Alert severity="error">{Object.keys(ask.fields).length > 0 ? t('Some fields need a correction. Choose “Change” on the page of this gig to see them.') : t('This did not work: {{problem}}', { problem: t(ask.problem) })}</Alert>}
    </Stack>
  );
}

type OneProps = Readonly<{ at: string; desk: GigDesk; post: Post; email: string; onChange: () => void; onGone: () => void }>;

function One({ at, desk, post, email, onChange, onGone }: OneProps) {
  const confirm = useConfirm();
  const [editing, setEditing] = useState(false);
  const { gig, status } = post;
  const busy = post.ask?.state === 'sent';
  const send = (path: string, method: 'POST' | 'DELETE') => request<{ deleted?: boolean }>(`${at}${path}`, { method, body: {} })
    .then((said) => (said.deleted ? onGone() : onChange()), (failed: unknown) => notifyError(errorMessage(failed)));
  const close = async () => {
    if (await confirm({ title: t('Close this gig?'), message: t('The board does not show it any more. You can open it again.'), confirmLabel: t('Close it') })) await send('/close', 'POST');
  };
  const remove = async () => {
    if (await confirm({ title: t('Delete this gig?'), message: t('It is gone for good, and so is the list of who is interested.'), confirmLabel: t('Delete it'), destructive: true })) await send('', 'DELETE');
  };
  if (editing) {
    return <Card title={t('Change this gig')}><Editor at={at} desk={desk} post={post} onSent={() => { setEditing(false); onChange(); }} onClose={() => setEditing(false)} /></Card>;
  }
  const days = [gig.workStart, gig.workEnd].filter(Boolean).map(formatDate);
  return (
    <>
      <Card title={gig.title} action={<Standing of={post} />}>
        <Stack spacing={3}>
          <News of={post} />
          {isOver(post) && <Alert severity="info">{t('Its last day is over, so the board does not show it any more. Change the days to show it again.')}</Alert>}
          {gig.description && <Prose>{gig.description}</Prose>}
          <KeyValues items={[
            [t('Kind of work'), desk.categories.find((c) => c.id === gig.category)?.name ?? gig.category],
            [t('Roles'), gig.roles.join(', ')],
            [t('Days'), days.join(' – ')],
            [t('Where'), [gig.place, gig.area, gig.city].filter(Boolean).join(', ')],
            [t('Budget'), gig.budget === null ? t('To agree on') : `${formatMoney(gig.budget, desk.currency)} · ${t(PER[gig.budgetPer as keyof typeof PER])}`],
            [t('People needed'), gig.openings],
          ]} />
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button variant="contained" disabled={busy} onClick={() => setEditing(true)}>{t('Change')}</Button>
            {status === 'open' && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void close()}>{t('Close')}</Button>}
            {status === 'closed' && <Button variant="outlined" color="inherit" disabled={busy} onClick={() => void send('/reopen', 'POST')}>{t('Open again')}</Button>}
            <Button color="error" disabled={busy} onClick={() => void remove()}>{t('Delete')}</Button>
          </Stack>
        </Stack>
      </Card>
      <Card title={t('Who is interested')}>
        <Stack spacing={2}>
          <Alert severity="info">{t('This page never shows a phone number or an email address. When you ask for a contact, we send it by email to {{email}}, and write down your name and your reason. Use it for this gig only.', { email })}</Alert>
          {post.interests.length === 0 && <Empty>{t('Nobody is interested yet')}</Empty>}
          <Stack component="ul" aria-label={t('Who is interested')} spacing={2} sx={{ m: 0, p: 0, listStyle: 'none' }}>
            {post.interests.map((i) => <Person key={i.id} at={at} person={i} email={email} onChange={onChange} />)}
          </Stack>
        </Stack>
      </Card>
    </>
  );
}

/** Text as it was typed. */
const Prose = ({ children }: Readonly<{ children: ReactNode }>) => <Typography variant="body1" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{children}</Typography>;

function Person({ at, person: p, email, onChange }: Readonly<{ at: string; person: Interested; email: string; onChange: () => void }>) {
  const [asking, setAsking] = useState(false);
  const years = p.experienceYears > 0 ? tn(p.experienceYears, '{{count}} year of experience', '{{count}} years of experience') : t('New to this work');
  return (
    <Stack component="li" spacing={1.5} sx={{ p: 2, border: 1, borderColor: 'divider', borderRadius: 2, overflowWrap: 'anywhere' }}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="h3">{p.name}</Typography>
        <StatusChip label={p.available ? t('Takes work now') : t('Busy now')} tone={p.available ? 'good' : 'neutral'} />
      </Stack>
      <Typography variant="body2" color="text.secondary">{[[p.area, p.city].filter(Boolean).join(', '), years, ...p.categories].filter(Boolean).join(' · ')}</Typography>
      {p.skills.length > 0 && <Typography variant="body2">{t('Skills: {{skills}}', { skills: p.skills.join(', ') })}</Typography>}
      {p.message && <Prose>{`“${p.message}”`}</Prose>}
      {p.bio && <Prose>{p.bio}</Prose>}
      {p.portfolioUrl && <Link href={p.portfolioUrl} target="_blank" rel="noopener noreferrer nofollow" sx={{ py: 1.5, alignSelf: 'flex-start' }}>{t('See their work')}</Link>}
      <Stack role="status" sx={{ '&:empty': { display: 'none' } }}>
        {p.contact === 'sent' && <Alert severity="info">{t('You asked for this contact. The answer shows here by itself.')}</Alert>}
        {p.contact === 'late' && <Alert severity="warning">{t('The answer takes longer than usual. Look into your emails, or ask again.')}</Alert>}
        {p.contact === 'refused' && <Alert severity="error">{t('The contact was not sent: {{problem}}', { problem: t(p.problem) })}</Alert>}
        {p.contact === 'done' && <Alert severity="success">{t('The contact is on its way to {{email}}.', { email })}</Alert>}
      </Stack>
      {asking
        ? <Reason at={at} person={p} onSent={() => { setAsking(false); onChange(); }} onClose={() => setAsking(false)} />
        : p.contact !== 'sent' && <Button variant="outlined" color="inherit" onClick={() => setAsking(true)} aria-label={t('Ask for the contact of {{name}}', { name: p.name })} sx={{ alignSelf: 'flex-start' }}>{p.contact ? t('Ask again') : t('Ask for the contact')}</Button>}
    </Stack>
  );
}

const Buttons = ({ label, onClose }: Readonly<{ label: string; onClose: () => void }>) => (
  <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
    <FormSubmit busyLabel={t('Sending…')}>{label}</FormSubmit>
    <Button color="inherit" onClick={onClose}>{t('Cancel')}</Button>
  </Stack>
);

function Reason({ at, person, onSent, onClose }: Readonly<{ at: string; person: Interested; onSent: () => void; onClose: () => void }>) {
  const form = useSchemaForm(reasonSchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => { await request(`${at}/contacts`, { method: 'POST', body: { interest: person.id, reason } }); onSent(); },
  });
  return (
    <Form form={form} label={t('Ask for the contact of {{name}}', { name: person.name })}>
      <FormText name="reason" label={t('Why do you need it?')} required autoFocus multiline minRows={2} hint={t('The organization can read this.')} />
      <Buttons label={t('Send it to my email')} onClose={onClose} />
    </Form>
  );
}

const EMPTY: Gig = { title: '', description: '', category: '', roles: [], workStart: '', workEnd: '', city: '', area: '', place: '', budget: null, budgetPer: 'gig', openings: 1 };
/** Two fields beside each other, under each other on a phone. */
const Pair = ({ children }: Readonly<{ children: ReactNode }>) => <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: 'minmax(0, 1fr)', sm: 'repeat(2, minmax(0, 1fr))' } }}>{children}</Box>;

type EditorProps = Readonly<{ at: string; desk: GigDesk; post: Post | null; onSent: (post: Post) => void; onClose: () => void }>;

function Editor({ at, desk, post, onSent, onClose }: EditorProps) {
  // After a no, what was sent is there again with what is wrong at each field.
  const refused = post?.ask?.state === 'refused' ? post.ask : null;
  const first = refused?.gig ?? post?.gig ?? EMPTY;
  const rolesOf = (kind: string) => desk.categories.find((c) => c.id === kind)?.roles ?? [];
  // One key for one open form: however often it is sent, it is one gig.
  const [key] = useState(() => crypto.randomUUID());
  const form = useSchemaForm(gigSchema(rolesOf), {
    defaultValues: { ...first, budget: String(first.budget ?? ''), openings: String(first.openings) },
    onSubmit: async (gig) => {
      const sent = await request<Post>(at, post ? { method: 'PUT', body: { gig } } : { method: 'POST', body: { key, gig } });
      notifySuccess(t('Your gig is sent.'));
      onSent(sent);
    },
  });
  const { setError } = form;
  const [wrong] = useState(refused?.fields ?? {});
  useEffect(() => {
    for (const [name, message] of Object.entries(wrong)) setError(name as 'title', { type: 'server', message: t(message) });
  }, [wrong, setError]);
  const kind = useWatch({ control: form.control, name: 'category' });
  // What it had stays in the lists when the organization took it away.
  const kinds = desk.categories.map((c) => ({ value: c.id, label: c.name }));
  if (first.category && !kinds.some((k) => k.value === first.category)) kinds.push({ value: first.category, label: first.category });
  const roles = [...new Set([...rolesOf(kind), ...(kind === first.category ? first.roles : [])])];
  return (
    <Form form={form} label={post ? t('Change this gig') : t('Post a gig')}>
      <Stack spacing={3}>
        <Typography variant="body2">{t('Everyone can read this on the board. Leave phone numbers, emails and links out.')}</Typography>
        <FormText name="title" label={t('What is the work?')} required />
        <FormSelect name="category" label={t('Kind of work')} required options={kinds} onChange={() => form.setValue('roles', [])} hint={desk.categories.find((c) => c.id === kind)?.description} />
        {roles.length > 0 && <FormAutocomplete name="roles" label={t('Roles')} required multiple options={roles.map((r) => ({ value: r, label: r }))} hint={t('Who do you need? Pick up to 10.')} />}
        <FormText name="description" label={t('More about it')} multiline minRows={4} />
        <Pair>
          <FormDate name="workStart" label={t('First day of work')} />
          <FormDate name="workEnd" label={t('Last day of work')} hint={t('After this day the gig leaves the board.')} />
          <FormText name="city" label={t('City')} required />
          <FormText name="area" label={t('Area')} hint={t('A part of the city')} />
        </Pair>
        <FormText name="place" label={t('Place')} hint={t('A venue or an address that everyone may read')} />
        <Pair>
          <FormMoney name="budget" label={t('Budget')} currency={desk.currency} hint={t('Leave it empty to agree on it later.')} />
          <FormSelect name="budgetPer" label={t('The budget is for')} options={Object.entries(PER).map(([value, label]) => ({ value, label: t(label) }))} />
        </Pair>
        <FormNumber name="openings" label={t('How many people do you need?')} required />
        <Buttons label={post ? t('Send the change') : t('Send the gig')} onClose={onClose} />
      </Stack>
    </Form>
  );
}
