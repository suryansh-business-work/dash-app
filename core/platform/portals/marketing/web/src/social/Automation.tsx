/** What goes out without a person: answers that wait for a yes, AI and keyword rules with their limits, and the accounts behind them. */
import {
  canManage, Card, Form, formatValue, FormCheckboxes, FormNumber, FormSelect, FormSubmit, FormSwitch, FormTags, FormText, notifySuccess, SectionHeader, StatusChip, UrlTabs, useApi, usePortal, useSchemaForm, withQuery,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Avatar from '@mui/material/Avatar';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { QuietHours } from '../campaigns/CampaignSettings.tsx';
import { choices, Empty, HOURS, Loading, networkName, Problem, Status, useRun } from '../common.tsx';
import { automationSchema } from '../schemas.ts';
import { Insights } from '../planner/Insights.tsx';
import {
  accountName, accountPosts, choosePage, decideAction, insightsPath, LANGUAGES, pagesOf, saveAutomation, social, syncAccount, when,
  type Account, type Accounts as AccountList, type Action, type Actions, type Automation as Settings, type AutomationView, type NetworkPage, type NetworkPost, type Totals,
} from './api.ts';
import { Rules } from './Rules.tsx';

export function Automation({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Let AI and keyword rules answer comments and messages, within your limits. Everything is off until you switch it on." />
      <UrlTabs
        label="Automatic replies"
        items={[
          { value: 'answers', label: 'Answers', content: <Answers /> },
          { value: 'settings', label: 'Settings', content: <AutomationSettings /> },
          { value: 'rules', label: 'Keyword rules', content: <Rules /> },
          { value: 'accounts', label: 'Accounts', content: <Accounts /> },
        ]}
      />
    </Stack>
  );
}

// ---- Answers ----

const STATES: Record<string, string> = { waiting: 'Waiting for a yes', scheduled: 'Goes out soon', sent: 'Sent', failed: 'Failed', skipped: 'Skipped', rejected: 'Dropped' };
const KINDS: Record<string, string> = { reply: 'Answer a comment', 'private-reply': 'Message the commenter', message: 'Answer a message', hide: 'Hide a comment' };

const SOURCES: Record<string, string> = { ai: 'AI', 'follow-up': 'Follow-up' };

function Answers() {
  const { org } = usePortal();
  const [state, setState] = useState('waiting');
  const list = useApi<Actions>(withQuery(social(org.slug, 'actions'), `state=${state}`));
  const c = list.data?.counts;
  return (
    <Stack spacing={2}>
      <TextField select label="Show" value={state} onChange={(e) => setState(e.target.value)} sx={{ maxWidth: 320 }}>
        {Object.entries(STATES).map(([value, label]) => <MenuItem key={value} value={value}>{label}{c ? ` (${c[value as keyof typeof c]})` : ''}</MenuItem>)}
      </TextField>
      {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
      {list.data?.actions.length === 0 && <Empty>Nothing here. What AI and your rules want to say shows up in this list, with the reason when it did not go out.</Empty>}
      {list.data?.actions.map((a) => <Answer key={a.id} action={a} onDone={list.reload} />)}
    </Stack>
  );
}

function Answer({ action: a, onDone }: Readonly<{ action: Action; onDone: () => void }>) {
  const { org } = usePortal();
  const [busy, run] = useRun();
  const [text, setText] = useState(a.text);
  const open = a.state === 'waiting' || a.state === 'scheduled';
  const decide = (yes: boolean) => run(() => decideAction(org.slug, a.id, yes, yes ? text : undefined), yes ? 'Sent on its way.' : 'Dropped.').then(onDone);
  return (
    <Paper variant="outlined" component="article" aria-label={`${KINDS[a.kind]}: ${a.to}`} sx={{ p: 2 }}>
      <Stack spacing={1.25}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', rowGap: 0.5 }}>
          <Typography sx={{ fontWeight: 600 }}>{KINDS[a.kind]}</Typography>
          <StatusChip label={SOURCES[a.source] ?? `Rule: ${a.ruleName}`} tone="info" />
          <Status value={a.state} />
          <Typography variant="caption" color="text.secondary">{networkName(a.network)} · {when(a.sent ?? a.due)}</Typography>
        </Stack>
        <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{a.to || 'Somebody'} wrote: {a.about || 'no words'}</Typography>
        {open && a.text ? <TextField label="Answer" value={text} onChange={(e) => setText(e.target.value)} multiline fullWidth /> : a.text && <Typography sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{a.text}</Typography>}
        {a.error && <Typography variant="body2" color={a.state === 'failed' ? 'error' : 'text.secondary'}>{a.error}</Typography>}
        {open && (
          <Stack direction="row" spacing={1}>
            <Button variant="contained" disabled={busy || (Boolean(a.text) && !text.trim())} onClick={() => decide(true)}>{a.kind === 'hide' ? 'Hide it' : 'Send now'}</Button>
            <Button color="inherit" disabled={busy} onClick={() => decide(false)}>Drop</Button>
          </Stack>
        )}
      </Stack>
    </Paper>
  );
}

// ---- Settings ----

function AutomationSettings() {
  const { org } = usePortal();
  const view = useApi<AutomationView>(social(org.slug, 'automation'));
  if (!view.data) return view.error ? <Problem error={view.error} retry={view.reload} /> : <Loading />;
  return <SettingsForm key={view.data.settings.version} view={view.data} reload={view.reload} />;
}

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };

function SettingsForm({ view: { settings: s, accounts, canManage, reading }, reload }: Readonly<{ view: AutomationView; reload: () => void }>) {
  const { org } = usePortal();
  const text = (n: number) => String(n);
  const form = useSchemaForm(automationSchema, {
    defaultValues: {
      ...s, daily: text(s.daily), gap: text(s.gap), maxAge: text(s.maxAge), delay: text(s.delay), quietFrom: text(s.quietFrom), quietTo: text(s.quietTo), offset: text(s.offset), followAfter: text(s.followAfter), closeAfter: text(s.closeAfter), chatFrom: text(s.chatFrom), chatTo: text(s.chatTo),
    },
    onSubmit: async (v) => {
      await saveAutomation(org.slug, { ...s, ...(v as unknown as Settings) });
      notifySuccess('Settings saved.');
      reload();
    },
  });
  const locked = { disabled: !canManage };
  const answer = { disabled: !canManage || !form.watch('answer') };
  const byAi = { disabled: !canManage || !(form.watch('answer') || form.watch('answerChats')) };
  return (
    <Form form={form} label="Automatic replies">
      {!canManage && <Alert severity="info">Only managers change these settings.</Alert>}
      {reading.error && <Alert severity="warning">AI could not read the newest comments: {reading.error}</Alert>}
      <Card title="Switches">
        <Stack spacing={1.5}>
          <FormSwitch name="read" label="AI reads every new comment" hint="It notes the mood, how urgent it is, whether it looks like a lead, and suggests an answer. Nothing goes out." {...locked} />
          <FormSwitch name="answer" label="AI answers comments" {...locked} />
          <FormSwitch name="rules" label="Keyword rules answer comments and messages" {...locked} />
          <FormSwitch name="answerChats" label="AI answers direct messages no rule fits" hint="It leaves complaints, and anything it cannot know, to people." {...locked} />
          <FormSwitch name="followUp" label="Follow up when somebody goes quiet" hint="One more message after yours stayed without an answer. Once, and only while the network still takes messages." {...locked} />
          <FormCheckboxes name="accounts" label="For these accounts" options={accounts.map((a) => ({ value: a.connection, label: `${accountName(a)} (${networkName(a.network)})` }))} hint={accounts.length === 0 ? 'No account is connected yet. Connect one in the Integrations portal.' : undefined} {...locked} />
        </Stack>
      </Card>
      <Card title="What AI does">
        <Stack spacing={1.5}>
          <FormSwitch name="approve" label="Ask a person before an AI answer goes out" hint="An answer with a link, a number or an address always waits for a person." {...byAi} />
          <FormCheckboxes name="sentiments" label="Comments it answers" options={choices({ positive: 'Positive', neutral: 'Neutral', negative: 'Negative' })} {...answer} />
          <FormSwitch name="hide" label="Hide comments AI flags as abuse or spam" {...answer} />
          <FormText name="guidelines" label="What AI should keep to" hint="For example: answer in the language they write in; never talk about prices." multiline minRows={3} {...locked} />
        </Stack>
      </Card>
      {form.watch('answerChats') && <ChatAnswers own={form.watch('chatHours') !== 'always'} locked={!canManage} />}
      {form.watch('followUp') && (
        <Card title="Follow-up">
          <Stack spacing={2}>
            <FormNumber name="followAfter" label="Hours of silence before it" hint="1 to 20: networks take messages for 24 hours after the person wrote." {...locked} />
            <FormText name="followText" label="What it says" hint="{name}, {first_name}, {handle} and {business} are filled in." multiline minRows={2} {...locked} />
          </Stack>
        </Card>
      )}
      <Card title="Limits">
        <Stack spacing={2}>
          <Box sx={two}>
            <FormNumber name="daily" label="Answers a day for each account" {...locked} />
            <FormNumber name="gap" label="Hours before the same person gets another" {...locked} />
            <FormNumber name="maxAge" label="Leave comments older than (hours)" {...locked} />
            <FormNumber name="delay" label="Wait before answering (minutes)" {...locked} />
            <FormNumber name="closeAfter" label="Close quiet chats after (days)" hint="0 closes none. Who waits for an answer stays open; a new message opens a chat again." {...locked} />
          </Box>
          <FormSwitch name="quietOn" label="Send nothing at night; it goes out in the morning" {...locked} />
          <QuietHours offset={s.offset} locked={!canManage} off={!form.watch('quietOn')} />
        </Stack>
      </Card>
      <Card title="Left to people">
        <Stack spacing={2}>
          <FormTags name="hold" label="Words only a person answers" {...locked} />
          <FormTags name="stop" label="Words that stop automatic messages" hint="Who writes only this gets no automatic message any more." {...locked} />
          <FormSwitch name="late" label="People may answer messages up to 7 days later" hint="Meta has to give your app the Human Agent permission first." {...locked} />
        </Stack>
      </Card>
      {canManage && <div><FormSubmit>Save settings</FormSubmit></div>}
    </Form>
  );
}

const HOURS_OF_AI = choices({ always: 'At any hour', between: 'Only between these hours', outside: 'Only outside these hours' });

/** How AI answers direct messages: when, how it sounds, what it knows, and when it leaves a chat alone. */
function ChatAnswers({ own, locked }: Readonly<{ own: boolean; locked: boolean }>) {
  const lock = { disabled: locked };
  return (
    <Card title="AI in direct messages">
      <Stack spacing={2}>
        <Box sx={two}>
          <FormSelect name="chatHours" label="When AI answers" options={HOURS_OF_AI} hint={own ? 'These hours count instead of the night rest below.' : undefined} {...lock} />
          <FormSelect name="language" label="Language" none="The one the person writes in" options={LANGUAGES.map((l) => ({ value: l, label: l }))} {...lock} />
          {own && <FormSelect name="chatFrom" label="AI starts at" options={HOURS} {...lock} />}
          {own && <FormSelect name="chatTo" label="AI stops at" options={HOURS} {...lock} />}
        </Box>
        <FormText name="tone" label="How it sounds" hint="For example: friendly, short, no jargon." {...lock} />
        <FormText name="knowledge" label="What it knows" hint="Facts it may use: opening hours, prices, address, rules. It leaves to people what is not here." multiline minRows={4} {...lock} />
        <FormText name="assistantLine" label="Line that says it is an assistant" hint="Stands above its first message in a chat. For example: I am the assistant of the café; a person reads along." {...lock} />
        <FormSwitch name="pauseChats" label="Stay out of a chat it left to people" hint="Until somebody presses “Let AI answer again” in the chat." {...lock} />
      </Stack>
    </Card>
  );
}

// ---- Accounts ----

const HEALTH: Record<string, ['good' | 'warn' | 'bad' | 'neutral', string]> = { connected: ['good', 'Connected'], reconnect: ['warn', 'Reconnect needed'], error: ['bad', 'Not working'], off: ['neutral', 'Switched off'] };
const CAN: Array<[keyof Account['can'], string]> = [['reply', 'Answer comments'], ['hide', 'Hide comments'], ['remove', 'Delete comments'], ['message', 'Direct messages'], ['mentions', 'Mentions'], ['hashtags', 'Hashtags']];

/** How an account's webhooks do, in one sentence. */
export function hooksText({ possible, address, signed, lastAt }: Account['webhooks']): [tone: 'good' | 'warn' | 'neutral', text: string] {
  if (!possible) return ['neutral', 'This network is read every few minutes; it sends no events.'];
  if (!address) return ['warn', 'No webhook address yet: comments and messages come with the next read, not at once. Make one in the Integrations portal.'];
  if (!signed) return ['warn', 'Events are refused: their signature cannot be checked without the app secret. Add it in the Integrations portal.'];
  return lastAt ? ['good', `Events arrive at once. The last one came ${when(new Date(lastAt).getTime())}.`] : ['warn', 'The address is ready, but no event has come yet. Subscribe to the events in the Integrations portal.'];
}

function Accounts() {
  const { org, session } = usePortal();
  const manages = canManage(session, org);
  const list = useApi<AccountList>(social(org.slug, 'accounts'));
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  return (
    <Stack spacing={2}>
      <AllTogether />
      {list.data.accounts.length === 0 && (
        <Empty>No account is connected. Connect one in the Integrations portal and switch on “Read figures and comments” there; followers, posts and comments come here by themselves.</Empty>
      )}
      {list.data.accounts.map((a) => <AccountCard key={a.connection} account={a} canManage={manages} reload={list.reload} />)}
    </Stack>
  );
}

/** Likes, comments, shares and views of every post that was read, on all accounts together. */
function AllTogether() {
  const { org } = usePortal();
  const totals = useApi<Totals>(social(org.slug, 'totals'));
  const t = totals.data?.total;
  const boost = totals.data?.boost;
  if (!t || !boost || t.posts + boost.ads.length === 0) return null;
  const line = [figure(totals.data!.followers, 'followers'), figure(t.likes, 'likes'), figure(t.comments, 'comments'), figure(t.shares, 'shares'), figure(t.views, 'views')];
  return (
    <Paper variant="outlined" component="section" aria-label="All accounts together" sx={{ p: 2 }}>
      <Typography sx={{ fontWeight: 600 }}>All accounts together, {formatValue(t.posts, 'number')} posts</Typography>
      <Typography variant="body2">{line.filter(Boolean).join(' · ')}</Typography>
      {boost.total.map((b) => (
        <Typography key={b.currency} variant="body2" sx={{ fontWeight: 600, mt: 1 }}>
          Spent on boosts and ads: {money(b.spend, b.currency)} · {formatValue(b.impressions, 'number')} times shown · {formatValue(b.clicks, 'number')} clicks
        </Typography>
      ))}
      {boost.ads.slice(0, 5).map((a) => (
        <Typography key={a.id} variant="caption" component="p" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
          {a.name || 'An ad'}: {money(a.spend, a.currency)}, reached {formatValue(a.reach, 'number')}, {a.status.toLowerCase()}
          {a.url && <Link href={a.url} target="_blank" rel="noopener noreferrer" sx={{ ml: 1 }}>Open</Link>}
        </Typography>
      ))}
    </Paper>
  );
}

const money = (n: number, currency: string) => `${currency} ${n.toLocaleString('en-IN', { maximumFractionDigits: 2 })}`

function AccountCard({ account: a, canManage, reload }: Readonly<{ account: Account; canManage: boolean; reload: () => void }>) {
  const [choosing, setChoosing] = useState(false);
  const { org } = usePortal();
  const [busy, run] = useRun();
  const [open, setOpen] = useState(false);
  const [tone, label] = HEALTH[a.status] ?? ['neutral', a.status];
  const [hookTone, hooks] = hooksText(a.webhooks);
  const name = accountName(a);
  return (
    <Paper variant="outlined" component="section" aria-label={name} sx={{ p: 2 }}>
      <Stack spacing={1.25}>
        <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', flexWrap: 'wrap', rowGap: 1 }}>
          <Avatar src={a.picture || undefined} alt="">{name.slice(0, 1).toUpperCase()}</Avatar>
          <Box sx={{ flex: 1, minWidth: 180 }}>
            <Typography sx={{ fontWeight: 600 }}>{name}</Typography>
            <Typography variant="body2" color="text.secondary">
              {[networkName(a.network), figure(a.followers, 'followers'), figure(a.posts, 'posts')].filter(Boolean).join(' · ')}
            </Typography>
          </Box>
          <StatusChip label={label} tone={tone} />
          <Button disabled={busy || a.status === 'off'} onClick={() => run(() => syncAccount(org.slug, a.connection), 'It is being read. New figures show up in a moment.').then(reload)} aria-label={`Read ${name} now`}>Read now</Button>
          {canManage && a.status === 'connected' && ['facebook', 'linkedin'].includes(a.network) && <Button onClick={() => setChoosing(true)} aria-label={`Choose the Page of ${name}`}>Choose the Page</Button>}
          <Button onClick={() => setOpen(!open)} aria-expanded={open} aria-label={`Posts of ${name}`}>Posts</Button>
        </Stack>
        {a.error && <Alert severity="warning">{a.error}</Alert>}
        <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', rowGap: 1 }}>
          {CAN.map(([k, text]) => <StatusChip key={k} label={a.can[k] ? text : `${text}: no`} tone={a.can[k] ? 'good' : 'neutral'} />)}
        </Stack>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <StatusChip label="Webhook" tone={hookTone} />
          <Typography variant="body2" color="text.secondary">{hooks}</Typography>
        </Stack>
        <Typography variant="caption" color="text.secondary">{a.synced ? `Last read ${when(a.synced)}` : 'Not read yet'}</Typography>
        {open && <Posts account={a.connection} />}
        {choosing && <PageDialog account={a} onClose={() => setChoosing(false)} onDone={() => { setChoosing(false); reload(); }} />}
      </Stack>
    </Paper>
  );
}

/** One sign-in may reach several Pages; the account posts as the one picked here. */
function PageDialog({ account: a, onClose, onDone }: Readonly<{ account: Account; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const list = useApi<{ pages: NetworkPage[] }>(pagesOf(org.slug, a.connection));
  const [busy, run] = useRun();
  const choose = async (p: NetworkPage) => {
    if (await run(() => choosePage(org.slug, a.connection, p.id), `Posts as ${p.name} from now on. Its figures come with the next read.`)) onDone();
  };
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="xs" aria-labelledby="pages-title">
      <DialogTitle id="pages-title">Choose the Page</DialogTitle>
      <DialogContent>
        {!list.data && (list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />)}
        {list.data?.pages.length === 0 && <Empty>This sign-in reaches no Page you may post to.</Empty>}
        <Stack spacing={1}>
          {list.data?.pages.map((p) => (
            <Button key={p.id} variant="outlined" disabled={busy || p.chosen} onClick={() => void choose(p)}>{p.chosen ? `${p.name} (chosen)` : p.name}</Button>
          ))}
        </Stack>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}

const figure = (n: number | null, what: string) => n !== null && `${formatValue(n, 'number')} ${what}`;

function Posts({ account }: Readonly<{ account: string }>) {
  const { org } = usePortal();
  const list = useApi<{ posts: NetworkPost[] }>(accountPosts(org.slug, account));
  if (!list.data) return list.error ? <Problem error={list.error} retry={list.reload} /> : <Loading />;
  if (list.data.posts.length === 0) return <Empty>No posts were read yet.</Empty>;
  return (
    <Stack spacing={1} component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
      {list.data.posts.map((p) => (
        <Box key={p.id} component="li" sx={{ borderTop: 1, borderColor: 'divider', pt: 1 }}>
          <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{p.text || 'A post without words'}</Typography>
          <Typography variant="caption" color="text.secondary">
            {[when(p.at), figure(p.likes, 'likes'), figure(p.comments, 'comments'), figure(p.shares, 'shares'), figure(p.views, 'views')].filter(Boolean).join(' · ')}
          </Typography>
          {p.url && <Link href={p.url} target="_blank" rel="noopener noreferrer" sx={{ ml: 1 }}>Open</Link>}
          {p.post && <Insights path={insightsPath(org.slug, account, p.post)} about={p.text || when(p.at)} />}
        </Box>
      ))}
    </Stack>
  );
}
