/**
 * The public gig board (`/gigs/<org>`, no sign-in): the open gigs with filters, joining as a freelancer, and the
 * freelancer's own profile. The private link of an email ends in `#me=<token>`; this browser keeps it, so that one tap
 * says "I'm interested". Nobody else's contact is on this page.
 */
import {
  ApiError, asError, Card, ColorModeProvider, ConfirmProvider, errorMessage, FormAutocomplete, FormCheckbox, FormDialog, FormNumber, FormPhone, FormSwitch, FormText,
  KeyValues, Loading, notifyError, notifySuccess, Problem, request, StatusChip, ToastHost, useApi, useConfirm, useDebounced, useSchemaForm, withQuery, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { Choice, many, Nothing, Row } from '../common.tsx';
import { EMAIL_ONLY, joinSchema, MESSAGE, needed, pay, profileForm, profileSchema, where, workDays, type GigFacts, type Offered, type Profile } from './model.ts';
import { Panel, Prose } from './parts.tsx';

type PublicGig = GigFacts & { id: string; title: string; description: string | null; categoryName: string; roles: string[] };
type Board = {
  org: string; intro: string; consent: string; currency: string; categories: Offered[]; cities: string[]; items: PublicGig[]; total: number; page: number; pageSize: number;
  asksQuestion: boolean;
};
type Me = { email: string; profile: Profile; confirmed: boolean; interested: string[] };
type Sum = { challenge: string; question: string };
type Done = { message: string };

/** The organization whose board a path opens, or null for the portal itself. */
export const boardOf = (pathname: string): string | null => /^\/gigs\/([a-z0-9-]+)\/?$/.exec(pathname)?.[1] ?? null;

const api = (org: string, path: string) => `/api/public/o/${encodeURIComponent(org)}/${path}`;
const send = <T,>(org: string, path: string, body: unknown) => request<T>(api(org, path), { method: 'POST', body });

const LINK = /^#me=([\w-]+)$/;
/** The private link: from the address once (and out of it, so that nobody copies it along), then from this browser. */
function readToken(key: string): string | null {
  const fresh = LINK.exec(window.location.hash)?.[1];
  if (fresh) {
    window.localStorage.setItem(key, fresh);
    window.history.replaceState(null, '', window.location.pathname);
  }
  return window.localStorage.getItem(key);
}

/** Who this browser is, and what it may do with that. */
function useMe(org: string) {
  const key = `gigs.me.${org}`;
  // Whoever opens the link of the email came for the profile.
  const [arrived] = useState(() => LINK.test(window.location.hash));
  const [token, setToken] = useState(() => readToken(key));
  const [me, setMe] = useState<Me | null>(null);
  const [stale, setStale] = useState(false);
  const [problem, setProblem] = useState<Error | null>(null);
  const forget = useCallback(() => { window.localStorage.removeItem(key); setToken(null); setMe(null); }, [key]);
  const tell = useCallback(async (path: string, body: object = {}) => setMe(await send<Me>(org, path, { token, ...body })), [org, token]);
  const leave = async () => { await send(org, 'freelancers/me/withdraw', { token }); forget(); };
  useEffect(() => {
    if (!token) return;
    tell('freelancers/me').catch((error: unknown) => {
      if (error instanceof ApiError && error.status === 404) { setStale(true); forget(); } else setProblem(asError(error));
    });
  }, [token, tell, forget]);
  return { me, arrived, stale, problem, tell, leave };
}
type Mine = ReturnType<typeof useMe>;

export function PublicGigs({ org }: Readonly<{ org: string }>) {
  return (
    <ColorModeProvider>
      <ConfirmProvider>
        <Box component="main" sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 4 }, px: 2 }}>
          <Box sx={{ maxWidth: 960, mx: 'auto' }}><BoardPage org={org} /></Box>
        </Box>
        <ToastHost />
      </ConfirmProvider>
    </ColorModeProvider>
  );
}

const ANY = { q: '', category: '', city: '' };

function BoardPage({ org }: Readonly<{ org: string }>) {
  const mine = useMe(org);
  const { me, arrived } = mine;
  const [filters, setFilters] = useState(ANY);
  const [page, setPage] = useState(1);
  const [panel, setPanel] = useState<'join' | 'link' | 'me' | null>(arrived ? 'me' : null);
  const [gig, setGig] = useState<PublicGig | null>(null);
  const used = Object.entries(useDebounced(filters)).filter(([, value]) => value.trim());
  const { data, error, reload } = useApi<Board>(withQuery(api(org, 'gigs'), new URLSearchParams([...used, ['page', String(page)]]).toString()));
  const set = (next: Partial<typeof ANY>) => { setFilters({ ...filters, ...next }); setPage(1); };
  const close = () => setPanel(null);

  const tap = async (g: PublicGig, message = '') => {
    setGig(null);
    if (!me?.confirmed) { setPanel(me ? 'me' : 'join'); return; }
    const interested = !me.interested.includes(g.id);
    try {
      await mine.tell(`gigs/${encodeURIComponent(g.id)}/interest`, { message, interested });
      notifySuccess(interested ? 'They know that you are interested.' : 'You are not on this gig any more.');
    } catch (failed) {
      notifyError(errorMessage(failed));
    }
  };

  if (error && !data) {
    return (
      <Stack spacing={2}>
        {error instanceof ApiError && error.status === 404 ? <Alert severity="info">There is no gig board here now.</Alert> : <Problem error={error} retry={reload} />}
        {me && <Card title="My profile"><Leave mine={mine} onGone={close} /></Card>}
      </Stack>
    );
  }
  if (!data) return <Loading />;
  return (
    <Stack spacing={3}>
      <Stack direction="row" sx={{ gap: 2, flexWrap: 'wrap', alignItems: 'flex-start' }}>
        <Box sx={{ flex: '1 1 300px', minWidth: 0 }}>
          <Typography variant="h1" sx={{ overflowWrap: 'anywhere' }}>Gigs at {data.org}</Typography>
          <Prose>{data.intro}</Prose>
        </Box>
        {me ? <Button variant="outlined" color="inherit" onClick={() => setPanel('me')}>My profile</Button> : <Button variant="contained" color="inherit" onClick={() => setPanel('join')}>Join as a freelancer</Button>}
      </Stack>
      {mine.stale && <Alert severity="info" action={<Button color="inherit" onClick={() => setPanel('link')}>Send a new link</Button>}>Your private link does not work any more.</Alert>}
      {mine.problem && <Alert severity="error">{mine.problem.message}</Alert>}
      {me && !me.confirmed && <Alert severity="warning" action={<Button color="inherit" onClick={() => setPanel('me')}>Finish it</Button>}>Your profile is not finished. Save it once, then you can answer gigs.</Alert>}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }} role="search">
        <TextField label="Search" placeholder="Role or words of the gig" size="small" value={filters.q} onChange={(e) => set({ q: e.target.value })} sx={{ flex: '2 1 220px' }} />
        <div style={{ flex: '1 1 160px' }}><Choice label="Category" value={filters.category} onChange={(category) => set({ category })} options={data.categories.map((c) => [c.id, c.name] as const)} allowEmpty="Every category" /></div>
        <div style={{ flex: '1 1 160px' }}><Choice label="City" value={filters.city} onChange={(city) => set({ city })} options={data.cities.map((c) => [c, c] as const)} allowEmpty="Every city" /></div>
      </Stack>
      <Typography variant="body2" color="text.secondary" role="status">{many(data.total, 'open gig', 'open gigs')}</Typography>
      {data.items.length === 0 && <Nothing>No open gig matches. Join, and come back for new ones.</Nothing>}
      {data.items.map((g) => {
        const taken = me?.interested.includes(g.id);
        return (
          <Card key={g.id} title={g.title} action={taken && <StatusChip label="You are interested" tone="good" />}>
            <Stack spacing={2}>
              <Facts gig={g} currency={data.currency} />
              <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
                {!taken && <Button variant="contained" color="inherit" onClick={() => void tap(g)} aria-label={`I’m interested in ${g.title}`}>I’m interested</Button>}
                <Button variant="outlined" color="inherit" onClick={() => setGig(g)} aria-label={`More about ${g.title}`}>More</Button>
              </Stack>
            </Stack>
          </Card>
        );
      })}
      {data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={page} onChange={(_, next) => setPage(next)} sx={{ alignSelf: 'center' }} />}
      {gig && <GigMore gig={gig} currency={data.currency} taken={me?.interested.includes(gig.id)} onTap={(message) => tap(gig, message)} onClose={() => setGig(null)} />}
      {panel === 'join' && <Join org={org} board={data} onLink={() => setPanel('link')} onClose={close} />}
      {panel === 'link' && <SendLink org={org} onClose={close} />}
      {panel === 'me' && me && <MyProfile me={me} mine={mine} categories={data.categories} onClose={close} />}
    </Stack>
  );
}

function Facts({ gig, currency }: Readonly<{ gig: PublicGig; currency: string }>) {
  return (
    <KeyValues columns={3} items={[
      ['Work', [gig.categoryName, ...gig.roles].join(', ')], ['Where', where(gig)], ['When', workDays(gig) || 'To agree'],
      ['Budget', pay(gig, currency) || 'To agree'], ['Needed', needed(gig)],
    ]} />
  );
}

/** One gig in full; a few words may go with the interest. */
function GigMore({ gig, currency, taken, onTap, onClose }: Readonly<{ gig: PublicGig; currency: string; taken?: boolean; onTap: (message: string) => Promise<void>; onClose: () => void }>) {
  const form = useSchemaForm(MESSAGE, { defaultValues: { message: '' }, onSubmit: ({ message }) => onTap(message) });
  return (
    <FormDialog title={gig.title} form={form} submitLabel={taken ? 'Not interested any more' : 'I’m interested'} busyLabel="Sending…" onClose={onClose}>
      <Facts gig={gig} currency={currency} />
      <Prose>{gig.description}</Prose>
      {!taken && <FormText name="message" label="A few words about you (optional)" multiline minRows={2} hint="Leave your phone number out: they get it when they want to call you" />}
    </FormDialog>
  );
}

/** The fields of a profile, in a new one and in one's own. `kept` was picked before and is not offered now. */
function ProfileFields({ categories, kept = [], children }: Readonly<{ categories: readonly Offered[]; kept?: readonly string[]; children?: ReactNode }>) {
  const kinds = [...categories.map((c) => ({ value: c.id, label: c.name })), ...kept.filter((id) => !categories.some((c) => c.id === id)).map((id) => ({ value: id, label: id }))];
  const roles = [...new Set(categories.flatMap((c) => c.roles))];
  return (
    <>
      <Row>
        <FormText name="name" label="Name" required autoComplete="name" />
        <FormPhone name="phone" label="Phone" required />
      </Row>
      <FormAutocomplete name="categories" label="Kinds of work" required multiple options={kinds} />
      <FormAutocomplete name="skills" label="What can you do?" required multiple freeSolo options={roles.map((r) => ({ value: r, label: r }))} hint="Pick one or type your own and press Enter" />
      <FormText name="city" label="City" required autoComplete="address-level2" />
      {children}
      <MoreFields title={t('More about you')}>
        <Stack spacing={2.5}>
          <FormText name="area" label="Area" hint="Where in the city you work" />
          <FormText name="bio" label="About you" multiline minRows={3} hint="Others read this: no phone numbers, emails or links here" />
          <Row>
            <FormText name="portfolioUrl" label="A link to your work" placeholder="https://" />
            <FormNumber name="experienceYears" label="Years of experience" />
          </Row>
          <FormSwitch name="available" label="I take work now" />
        </Stack>
      </MoreFields>
    </>
  );
}

function Join({ org, board, onLink, onClose }: Readonly<{ org: string; board: Board; onLink: () => void; onClose: () => void }>) {
  const asks = board.asksQuestion;
  const [told, setTold] = useState('');
  const sum = useApi<Sum>(asks ? api(org, 'challenge') : null);
  const form = useSchemaForm(joinSchema(asks), {
    defaultValues: { ...profileForm(), email: '', consent: false, answer: '', website: '' },
    onSubmit: async (values) => {
      try {
        const done = await send<Done>(org, 'freelancers', { ...values, challenge: sum.data?.challenge });
        setTold(done.message);
      } finally {
        // A sum works once.
        if (asks) sum.reload();
      }
    },
  });
  if (told) return <Panel title="One more step" onClose={onClose}>{told}</Panel>;
  return (
    <FormDialog title="Join as a freelancer" description={`${board.org} finds you by this profile. Your phone number and email stay hidden until someone needs them for work.`} submitLabel="Join" busyLabel="Sending…" maxWidth="md" form={form} onClose={onClose}>
      <Button color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={onLink}>I have a profile already</Button>
      <FormText name="email" label="Email" required type="email" autoComplete="email" hint="We send your private link here" />
      <ProfileFields categories={board.categories}>
        {sum.data && <FormText name="answer" label={sum.data.question} required slotProps={{ htmlInput: { inputMode: 'numeric' } }} />}
        {/* Only a robot fills this one. */}
        <Box aria-hidden sx={{ position: 'absolute', left: -9999, width: 1, height: 1, overflow: 'hidden' }}><FormText name="website" label="Website" autoComplete="off" slotProps={{ htmlInput: { tabIndex: -1 } }} /></Box>
        <FormCheckbox name="consent" label={board.consent} />
      </ProfileFields>
    </FormDialog>
  );
}

function SendLink({ org, onClose }: Readonly<{ org: string; onClose: () => void }>) {
  const [told, setTold] = useState('');
  const form = useSchemaForm(EMAIL_ONLY, {
    defaultValues: { email: '' },
    onSubmit: async (values) => setTold((await send<Done>(org, 'freelancers/link', values)).message),
  });
  if (told) return <Panel title="Check your email" onClose={onClose}>{told}</Panel>;
  return (
    <FormDialog title="Send my private link" description="It opens your profile without a password." submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormText name="email" label="Email" required autoFocus type="email" autoComplete="email" />
    </FormDialog>
  );
}

function MyProfile({ me, mine, categories, onClose }: Readonly<{ me: Me; mine: Mine; categories: readonly Offered[]; onClose: () => void }>) {
  const form = useSchemaForm(profileSchema, {
    defaultValues: profileForm(me.profile),
    onSubmit: async (profile) => {
      await mine.tell('freelancers/me/save', { profile });
      notifySuccess('Your profile is saved.');
      onClose();
    },
  });
  return (
    <FormDialog title="My profile" description={me.confirmed ? `Opened by your private link, for ${me.email}.` : 'Check it and save it once: then it counts.'} submitLabel={me.confirmed ? 'Save' : 'Save and finish'} maxWidth="md" form={form} onClose={onClose}>
      <ProfileFields categories={categories} kept={me.profile.categories} />
      <Typography variant="body2" color="text.secondary">You are interested in {many(me.interested.length, 'gig', 'gigs')}.</Typography>
      <Leave mine={mine} onGone={onClose} />
    </FormDialog>
  );
}

/** Taking one's profile down; it works while the board is closed too. */
function Leave({ mine, onGone }: Readonly<{ mine: Mine; onGone: () => void }>) {
  const confirm = useConfirm();
  const leave = async () => {
    const ask = { title: 'Take your profile down?', message: 'Your profile, your contact and every interest you showed are deleted at once.', confirmLabel: 'Take it down', destructive: true };
    if (!(await confirm(ask))) return;
    try {
      await mine.leave();
      notifySuccess('Your profile is deleted.');
      onGone();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return <Button color="error" sx={{ alignSelf: 'flex-start' }} onClick={() => void leave()}>Take my profile down</Button>;
}
