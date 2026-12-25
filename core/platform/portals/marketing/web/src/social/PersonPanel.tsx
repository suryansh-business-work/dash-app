/** Who is behind a chat: AI's verdict, the contact they are, what was sent, and when they opened our links. */
import { DetailDrawer, FormDialog, formatValue, FormSwitch, FormText, KeyValues, notifySuccess, PanelSection, ScoreRing, StatusChip, useApi, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, FormRecord, Loading, plural, Problem, useRun } from '../common.tsx';
import { personSchema, tieSchema } from '../schemas.ts';
import { judgeChat, keepPerson, personName, personPath, when, type ChatPerson, type Mood, type TrackedLink } from './api.ts';

const MOODS = { positive: ['Happy', 'good'], neutral: ['Neutral', 'neutral'], negative: ['Unhappy', 'bad'] } as const;

const WORTH = { negative: 0, neutral: 1, positive: 2 } as const;
/** Where the chat is going since AI read it before, and what helps. */
function direction(moods: Mood[]): string {
  const [before, now] = moods.slice(-2).map((m) => WORTH[m.mood]) as [number, number];
  if (now < before) return 'The mood got worse. Let a person answer soon.';
  return now > before ? 'The mood got better.' : 'The mood stayed the same.';
}

export function PersonPanel({ id, onClose, onChange }: Readonly<{ id: string; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const info = useApi<ChatPerson>(personPath(org.slug, id));
  const [busy, run] = useRun();
  const [asking, setAsking] = useState<'new' | 'tie' | null>(null);
  const d = info.data;
  const again = () => {
    info.reload();
    onChange();
  };
  if (!d) return <DetailDrawer open onClose={onClose} title="Person">{info.error ? <Problem error={info.error} retry={info.reload} /> : <Loading />}</DetailDrawer>;
  const { chat, contact } = d;
  const j = chat.judged;
  const moods = chat.moods ?? [];
  const judge = () => run(() => judgeChat(org.slug, id), 'AI read the chat.').then(again);
  return (
    <DetailDrawer open onClose={onClose} title={personName(chat)} subtitle={[d.account, plural(d.messages, 'message', 'messages')].filter(Boolean).join(' · ')}>
      <PanelSection title="What AI thinks" action={<Button disabled={busy} onClick={() => void judge()}>{busy ? 'Reading…' : j ? 'Read again' : 'Read the chat'}</Button>}>
        {!j && <Typography variant="body2" color="text.secondary">AI has not judged this chat yet. It gives a score, the mood and what the person needs.</Typography>}
        {j && (
          <Stack spacing={1.5}>
            <Stack direction="row" spacing={2} sx={{ alignItems: 'center' }}>
              <ScoreRing score={j.score} size={56} label="Lead score" />
              <Box sx={{ minWidth: 0 }}>
                <StatusChip label={MOODS[j.mood][0]} tone={MOODS[j.mood][1]} />
                <Typography variant="body2" sx={{ mt: 0.5 }}>{j.reason}</Typography>
              </Box>
            </Stack>
            <KeyValues items={[['Needs', j.need], ['Email', j.email], ['Phone', j.phone], ['Company', j.company], ['City', j.city], ['Read', when(chat.judgedAt)]]} />
            {moods.length > 1 && (
              <Box>
                <Typography variant="subtitle2">{direction(moods)}</Typography>
                {moods.toReversed().map((m) => <Typography key={m.at} variant="body2">{`${when(m.at)}: ${MOODS[m.mood][0]}, score ${m.score}`}</Typography>)}
              </Box>
            )}
          </Stack>
        )}
      </PanelSection>
      <PanelSection title="Contact">
        {contact ? (
          <Stack spacing={1}>
            <KeyValues items={[['Name', contact.name], ['Email', contact.email], ['Phone', contact.phone], ['Company', contact.company]]} />
            {!d.linked && <Typography variant="body2" color="text.secondary">This contact has the same handle, email or phone. Tie the chat to it if it is the same person.</Typography>}
          </Stack>
        ) : <Typography variant="body2" color="text.secondary">This person is not a contact yet.</Typography>}
        {chat.passedOn > 0 && <Typography variant="body2" sx={{ mt: 1 }}>Passed on as a lead on {when(chat.passedOn)}.</Typography>}
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', mt: 1 }}>
          {!contact && <Button variant="contained" onClick={() => setAsking('new')}>Make a contact</Button>}
          <Button onClick={() => setAsking('tie')}>{contact ? 'Tie or pass on' : 'Tie to a contact'}</Button>
        </Stack>
      </PanelSection>
      <PanelSection title={`Tracked links (${d.tracked.length})`}>
        {d.tracked.length === 0 && <Typography variant="body2" color="text.secondary">Switch on “Say when links are opened” in a message, and every open shows here.</Typography>}
        {d.tracked.map((t) => <Tracked key={t.link} link={t} />)}
      </PanelSection>
      <PanelSection title={`Links (${d.links.length})`}>
        {d.links.length === 0 && <Typography variant="body2" color="text.secondary">No links were sent.</Typography>}
        {d.links.map((l) => <Sent key={`${l.at} ${l.url}`} url={l.url} text={l.url} out={l.out} at={l.at} />)}
      </PanelSection>
      <PanelSection title={`Files (${d.files.length})`}>
        {d.files.length === 0 && <Typography variant="body2" color="text.secondary">No files were sent.</Typography>}
        {d.files.map((f) => <Sent key={`${f.at} ${f.url}`} url={f.url} text={`Open the ${f.kind || 'file'}`} out={f.out} at={f.at} />)}
      </PanelSection>
      {asking === 'new' && <ContactDialog person={d} onClose={() => setAsking(null)} onDone={() => { setAsking(null); again(); }} />}
      {asking === 'tie' && <TieDialog person={d} onClose={() => setAsking(null)} onDone={() => { setAsking(null); again(); }} />}
    </DetailDrawer>
  );
}

function Sent({ url, text, out, at }: Readonly<{ url: string; text: string; out: boolean; at: number }>) {
  return (
    <Box sx={{ py: 0.5 }}>
      <Link href={url} target="_blank" rel="noopener noreferrer" sx={{ overflowWrap: 'anywhere' }}>{text}</Link>
      <Typography variant="caption" color="text.secondary" component="div">{out ? 'You' : 'They'} · {when(at)}</Typography>
    </Box>
  );
}

/** One link of ours, with every time it was opened. */
function Tracked({ link: t }: Readonly<{ link: TrackedLink }>) {
  const [open, setOpen] = useState(false);
  return (
    <Box sx={{ py: 0.5 }}>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{t.url}</Typography>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <StatusChip label={t.clicks > 0 ? `Opened ${plural(t.clicks, 'time', 'times')}` : 'Not opened'} tone={t.clicks > 0 ? 'good' : 'neutral'} />
        <Typography variant="caption" color="text.secondary">Sent {when(t.sentAt)} by {t.by}</Typography>
        {t.opened.length > 0 && <Button size="small" aria-expanded={open} aria-label={`When ${t.url} was opened`} onClick={() => setOpen(!open)}>{open ? 'Hide' : 'When'}</Button>}
      </Stack>
      {open && (
        <Box sx={{ overflowX: 'auto' }}>
          <Table size="small" aria-label={`Opens of ${t.url}`}>
            <TableHead><TableRow><TableCell>When</TableCell><TableCell>Device</TableCell><TableCell>Place</TableCell></TableRow></TableHead>
            <TableBody>
              {t.opened.map((c) => (
                <TableRow key={c.at}>
                  <TableCell>{when(c.at)}</TableCell>
                  <TableCell>{[c.device, c.browser].filter(Boolean).join(', ') || '—'}</TableCell>
                  <TableCell>{[c.city, c.country].filter(Boolean).join(', ') || '—'}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
          {t.clicks > t.opened.length && <Typography variant="caption" color="text.secondary">The newest {formatValue(t.opened.length, 'number')} of {formatValue(t.clicks, 'number')}.</Typography>}
        </Box>
      )}
    </Box>
  );
}

type Ask = Readonly<{ person: ChatPerson; onClose: () => void; onDone: () => void }>;
const PassOn = ({ done }: Readonly<{ done: boolean }>) => (done ? <Empty>This person was passed on as a lead already.</Empty> : (
  <>
    <FormSwitch name="pass_on" label="Pass them on as a lead" hint="Tells the CRM and your other portals about this person. They need an email or a phone number." />
    <FormText name="need" label="What they want" multiline hint="Whoever takes care of them reads this." />
  </>
));

/** A new contact, filled in with what AI found in the chat. */
function ContactDialog({ person: { chat }, onClose, onDone }: Ask) {
  const { org } = usePortal();
  const j = chat.judged;
  const form = useSchemaForm(personSchema, {
    defaultValues: { name: j?.name || chat.name || chat.handle, email: j?.email ?? '', phone: j?.phone ?? '', company: j?.company ?? '', city: j?.city ?? '', need: j?.need ?? '', pass_on: false },
    onSubmit: async (v) => {
      await keepPerson(org.slug, chat.id, v);
      notifySuccess(`${v.name} is a contact now.`);
      onDone();
    },
  });
  return (
    <FormDialog title="Make a contact" description="What AI found in the chat is filled in. Check it before you save." submitLabel="Save contact" onClose={onClose} form={form}>
      <FormText name="name" label="Name" autoFocus />
      <MoreFields title={t('Contact')} defaultExpanded={Boolean(j?.email || j?.phone)}>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } }}>
          <FormText name="email" label="Email" />
          <FormText name="phone" label="Phone" />
        </Box>
      </MoreFields>
      <MoreFields title={t('Company')} defaultExpanded={Boolean(j?.company || j?.city)}>
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } }}>
          <FormText name="company" label="Company" />
          <FormText name="city" label="City" />
        </Box>
      </MoreFields>
      <MoreFields title={t('Pass on as a lead')}>
        <PassOn done={chat.passedOn > 0} />
      </MoreFields>
    </FormDialog>
  );
}

function TieDialog({ person: { chat, contact }, onClose, onDone }: Ask) {
  const { org } = usePortal();
  const form = useSchemaForm(tieSchema, {
    defaultValues: { contact: contact?.id ?? '', need: chat.judged?.need ?? '', pass_on: false },
    onSubmit: async (v) => {
      await keepPerson(org.slug, chat.id, v);
      notifySuccess('The chat is tied to the contact.');
      onDone();
    },
  });
  return (
    <FormDialog title="Tie to a contact" submitLabel="Save" onClose={onClose} form={form}>
      <FormRecord name="contact" module="contacts" label="Contact" />
      <PassOn done={chat.passedOn > 0} />
    </FormDialog>
  );
}
