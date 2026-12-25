/** Found contacts: people and businesses somebody found, waiting for a yes, a no or a name to look after them. */
import {
  Card, Form, formatDateTime, FormDialog, FormSelect, FormSubmit, FormSwitch, FormTags, FormText, KeyValues, notifySuccess, notifyWarning, SectionHeader, useApi, useDebounced, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import FormControlLabel from '@mui/material/FormControlLabel';
import Alert from '@mui/material/Alert';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import {
  decideFound, editFound, findContacts, foundPath, judgeFound, readWebsite, wroteTo, type DecideAnswer, type FoundContact, type FoundList,
} from './foundApi.ts';
import { Empty, FormRecord, Loading, plural, Problem, Status, useRun } from './common.tsx';
import { MissingDetails } from './MissingDetails.tsx';
import { decideSchema, findSchema, foundEditSchema, judgeSchema } from './schemas.ts';

const SOURCES: Array<[string, string]> = [['places', 'Businesses on the map'], ['web', 'Pages of the web'], ['instagram', 'Instagram profiles'], ['comments', 'People who commented on your posts']];
const FROM: Record<string, string> = Object.fromEntries(SOURCES);
const TABS: Array<[string, string]> = [['new', 'Waiting'], ['due', 'Reminder due'], ['added', 'Added'], ['left', 'Left out']];
const EMPTY: Record<string, string> = {
  new: 'Nobody waits for a decision. Search above to find people and businesses.',
  due: 'Nobody needs a reminder today.',
  added: 'Nobody was added yet. People you say yes to appear here.',
  left: 'Nobody was left out.',
};
const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' } } as const;

/** Says what a yes, a no or a new owner did for each of them, and what it could not do. */
export function said(a: DecideAnswer): void {
  const people = plural(a.done, 'person', 'people');
  if (a.failed === 0) {
    notifySuccess(`Done for ${people}.`);
    return;
  }
  const why = [...new Set(a.results.flatMap((r) => (r.ok ? [] : [r.error])))].join(' ');
  notifyWarning(`Done for ${people}. ${a.failed} could not be changed. ${why}`);
}

export function Found({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [status, setStatus] = useState('new');
  const [sort, setSort] = useState('');
  const [judging, setJudging] = useState(false);
  const [source, setSource] = useState('');
  const [owner, setOwner] = useState('');
  const [typed, setTyped] = useState('');
  const [page, setPage] = useState(1);
  const [ticked, setTicked] = useState<string[]>([]);
  const [deciding, setDeciding] = useState<{ action: 'add' | 'leave' | 'owner'; ids: string[] } | null>(null);
  const [editing, setEditing] = useState<FoundContact | null>(null);
  const [busy, run] = useRun();
  const q = useDebounced(typed);
  const list = useApi<FoundList>(foundPath(org.slug, { status: status === 'due' ? '' : status, view: status === 'due' ? 'due' : '', source, owner, q, page, sort }));
  const data = list.data;
  const reload = () => {
    setTicked([]);
    list.reload();
  };
  /** A change of what is listed starts again at the first page, with nobody chosen. */
  const filter = (set: (value: string) => void) => (value: string) => {
    set(value);
    setPage(1);
    setTicked([]);
  };
  const count = (key: string) => data?.counts[key];
  const restore = async (ids: string[]) => {
    if (await run(async () => said(await decideFound(org.slug, { ids, action: 'restore' })))) reload();
  };
  const look = async (c: FoundContact) => {
    const done = await run(async () => {
      const { learned } = await readWebsite(org.slug, c.id);
      if (learned.length > 0) notifySuccess(`Found ${learned.join(' and ')} on their website.`);
      else notifyWarning('Nothing new was found on their website.');
    });
    if (done) reload();
  };
  const wrote = async (c: FoundContact) => {
    if (await run(() => wroteTo(org.slug, c.id), `Noted that you wrote to ${c.name}.`)) reload();
  };
  const items = data?.items ?? [];
  const pages = data ? Math.max(1, Math.ceil(data.total / data.pageSize)) : 1;
  const pick = status !== 'added';
  const tick = (id: string, on: boolean) => setTicked(on ? [...ticked, id] : ticked.filter((x) => x !== id));
  return (
    <Stack spacing={3}>
      <SectionHeader title={title} description="Businesses, pages and commenters somebody found. Say yes to make them contacts, or no to leave them out; a no is remembered, so the next search does not bring them back." />
      {data && data.manager && <SearchCard connected={data.connected} onDone={reload} />}
      <MissingDetails />
      <Tabs value={status} onChange={(_, value: string) => filter(setStatus)(value)} aria-label="Found contacts">
        {TABS.map(([key, label]) => <Tab key={key} value={key} label={count(key) === undefined ? label : `${label} (${count(key)})`} />)}
      </Tabs>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '1fr 1fr 1fr 2fr' } }}>
        <TextField select label="Found by" value={source} onChange={(e) => filter(setSource)(e.target.value)} size="small">
          <MenuItem value="">Anywhere</MenuItem>
          {SOURCES.map(([value, label]) => <MenuItem key={value} value={value}>{label}</MenuItem>)}
        </TextField>
        <TextField select label="Looked after by" value={owner} onChange={(e) => filter(setOwner)(e.target.value)} size="small">
          <MenuItem value="">Anybody</MenuItem>
          <MenuItem value="none">Nobody</MenuItem>
          <MenuItem value={session.user.email}>Me</MenuItem>
        </TextField>
        <TextField select label="Order" value={sort} onChange={(e) => filter(setSort)(e.target.value)} size="small" slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">Newest first</MenuItem>
          <MenuItem value="fit">Best fit first</MenuItem>
        </TextField>
        <TextField label="Search" value={typed} onChange={(e) => filter(setTyped)(e.target.value)} size="small" placeholder="Name, email, phone or website" />
      </Box>
      {list.loading && !data && <Loading />}
      {list.error && !data && <Problem error={list.error} retry={list.reload} />}
      {data && items.length === 0 && <Empty>{EMPTY[status]}</Empty>}
      {pick && items.length > 0 && (
        <Stack direction="row" spacing={1.5} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
          <FormControlLabel
            label="Choose everybody on this page"
            control={<Checkbox checked={items.every((c) => ticked.includes(c.id))} onChange={(e) => setTicked(e.target.checked ? items.map((c) => c.id) : [])} />}
          />
          {ticked.length > 0 && status !== 'left' && (
            <>
              <Button variant="contained" onClick={() => setDeciding({ action: 'add', ids: ticked })}>Add {plural(ticked.length, 'person', 'people')}</Button>
              <Button onClick={() => setDeciding({ action: 'leave', ids: ticked })}>Leave out</Button>
              <Button onClick={() => setDeciding({ action: 'owner', ids: ticked })}>Give to someone</Button>
              <Button disabled={ticked.length > 10} title={ticked.length > 10 ? 'At most 10 at once' : undefined} onClick={() => setJudging(true)}>Judge with AI</Button>
            </>
          )}
          {ticked.length > 0 && status === 'left' && <Button variant="contained" disabled={busy} onClick={() => void restore(ticked)}>Bring {plural(ticked.length, 'person', 'people')} back</Button>}
        </Stack>
      )}
      {items.map((c) => (
        <Paper key={c.id} variant="outlined" sx={{ p: 2.5 }}>
          <Stack spacing={2}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'flex-start' }}>
              {pick && <Checkbox checked={ticked.includes(c.id)} onChange={(e) => tick(c.id, e.target.checked)} slotProps={{ input: { 'aria-label': `Choose ${c.name}` } }} />}
              <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                <Typography variant="h3" component="h3" sx={{ overflowWrap: 'anywhere' }}>{c.name}</Typography>
                <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{c.about}</Typography>
              </Box>
              <Status value={c.status} />
            </Stack>
            <KeyValues
              columns={3}
              items={[
                ['Email', c.email], ['Phone', c.phone], ['Website', c.website], ['Company', c.company], ['City', c.city],
                ['Found by', `${FROM[c.source] ?? c.source}${c.search ? `: ${c.search}` : ''}`], ['Looked after by', c.owner || 'Nobody'], ['Why it was left out', c.note],
              ].filter(([, value]) => value) as Array<[string, string]>}
            />
            <FirstMessage contact={c} busy={busy} onCopy={(text) => void run(() => navigator.clipboard.writeText(text), 'Copied.')} onWrote={() => void wrote(c)} />
            {c.same && <Alert severity="info">{c.same.name} is a contact already. Saying yes ties this person to them, so nobody is added twice.</Alert>}
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
              {c.status === 'new' && (
                <>
                  <Button variant="contained" onClick={() => setDeciding({ action: 'add', ids: [c.id] })}>Add as contact</Button>
                  <Button onClick={() => setDeciding({ action: 'leave', ids: [c.id] })}>Leave out</Button>
                  <Button onClick={() => setEditing(c)}>Edit</Button>
                  {c.website && <Button disabled={busy} onClick={() => void look(c)}>Look on their website</Button>}
                </>
              )}
              {c.status === 'left' && <Button disabled={busy} onClick={() => void restore([c.id])}>Bring back</Button>}
            </Stack>
          </Stack>
        </Paper>
      ))}
      {data && pages > 1 && (
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Button disabled={page <= 1} onClick={() => setPage(page - 1)}>Previous</Button>
          <Typography variant="body2">Page {page} of {pages}</Typography>
          <Button disabled={page >= pages} onClick={() => setPage(page + 1)}>Next</Button>
        </Stack>
      )}
      {deciding && (
        <DecideDialog
          {...deciding}
          onClose={() => setDeciding(null)}
          onDone={() => {
            setDeciding(null);
            reload();
          }}
        />
      )}
      {judging && (
        <JudgeDialog
          ids={ticked}
          onClose={() => setJudging(false)}
          onDone={() => {
            setJudging(false);
            setSort('fit');
            reload();
          }}
        />
      )}
      {editing && (
        <EditDialog
          contact={editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </Stack>
  );
}

/** What AI thinks of them and drafted, who wrote to them, and the button that notes it. Nothing is sent from here. */
function FirstMessage({ contact: c, busy, onCopy, onWrote }: Readonly<{ contact: FoundContact; busy: boolean; onCopy: (text: string) => void; onWrote: () => void }>) {
  const { fit, why, first, reminder, written, due } = c.outreach;
  const last = written.at(-1);
  const words = last ? reminder : first;
  const over = written.length > 2;
  const when = (ms: number) => formatDateTime(new Date(ms).toISOString());
  return (
    <Stack spacing={1}>
      {fit !== null && <Typography variant="body2"><strong>Fits {fit} of 100.</strong> {why}</Typography>}
      {last && <Typography variant="body2" color="text.secondary">{last.by} wrote {plural(written.length, 'time', 'times')}, last {when(last.at)}.{due > 0 ? ` Reminder due ${when(due)}.` : ''}</Typography>}
      {c.status === 'new' && !over && words && (
        <Paper variant="outlined" sx={{ p: 1.5 }}>
          <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{words}</Typography>
          <Button size="small" disabled={busy} onClick={() => onCopy(words)}>{last ? 'Copy the reminder' : 'Copy the first message'}</Button>
        </Paper>
      )}
      {c.status === 'new' && c.url && (
        <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap' }}>
          <Button size="small" href={c.url} target="_blank" rel="noreferrer" aria-label={`Open where ${c.name} was found`}>Open the page</Button>
          {!over && <Button size="small" disabled={busy} aria-label={`I wrote to ${c.name}`} onClick={onWrote}>I wrote to them</Button>}
        </Stack>
      )}
    </Stack>
  );
}

function JudgeDialog({ ids, onClose, onDone }: Readonly<{ ids: string[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(judgeSchema, {
    defaultValues: { about: '' },
    onSubmit: async ({ about }) => {
      const { done } = await judgeFound(org.slug, ids, about);
      notifySuccess(`AI looked at ${plural(done, 'person', 'people')}.`);
      onDone();
    },
  });
  return (
    <FormDialog title="Judge with AI" description="AI says how well each fits and drafts a first message and a reminder. You send them yourself, in the app of the network." submitLabel="Judge" onClose={onClose} form={form}>
      <FormText name="about" label="Who you look for, and why you write" multiline minRows={3} />
    </FormDialog>
  );
}

/** Looks for new people; only a manager, because a search costs money. */
function SearchCard({ connected, onDone }: Readonly<{ connected: string[]; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(findSchema, {
    defaultValues: { source: connected[0] ?? 'comments', what: '', area: '', owner: '' },
    onSubmit: async (values) => {
      const found = await findContacts(org.slug, values);
      notifySuccess(`${plural(found.added, 'new person', 'new people')} found, ${found.again} known already.`);
      onDone();
    },
  });
  const looksUp = form.watch('source') !== 'comments';
  return (
    <Card title="Find people">
      <Form form={form} label="Find people">
        <Box sx={two}>
          <FormSelect
            name="source"
            label="Where to look"
            options={SOURCES.map(([value, label]) => ({ value, label, disabled: !connected.includes(value === 'instagram' ? 'web' : value) && value !== 'comments' }))}
            hint="Businesses on the map, pages of the web and Instagram need a places or web search, connected in the Integrations portal."
          />
          {looksUp && <FormText name="what" label="What to look for" hint="A few words, for example: yoga studios." />}
          {looksUp && <FormText name="area" label="City or area" />}
          <FormText name="owner" label="Who looks after what is found" hint="An email address. Empty means you." />
        </Box>
        <div><FormSubmit busyLabel="Searching…">Search</FormSubmit></div>
      </Form>
    </Card>
  );
}

const DECIDE: Record<'add' | 'leave' | 'owner', { title: string; describe: string; submit: string }> = {
  add: { title: 'Add as contacts', describe: 'Somebody who is a contact already is tied to that contact, so nobody is added twice.', submit: 'Add' },
  leave: { title: 'Leave out', describe: 'They stay out of the lists, and the next search does not bring them back. You can bring them back from the list of those left out.', submit: 'Leave out' },
  owner: { title: 'Give to someone', describe: 'The person who looks after them sees them as theirs.', submit: 'Give' },
};

function DecideDialog({ action, ids, onClose, onDone }: Readonly<{ action: 'add' | 'leave' | 'owner'; ids: string[]; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(decideSchema, {
    defaultValues: { audience: '', tags: [], passOn: false, note: '', owner: '' },
    onSubmit: async (values) => {
      said(await decideFound(org.slug, { ids, action, ...values }));
      onDone();
    },
  });
  return (
    <FormDialog title={DECIDE[action].title} description={`${plural(ids.length, 'person', 'people')} chosen. ${DECIDE[action].describe}`} submitLabel={DECIDE[action].submit} maxWidth="md" onClose={onClose} form={form}>
      {action === 'add' && (
        <>
          <FormRecord name="audience" module="audiences" label="Also put them on a list" none="No list" />
          <FormTags name="tags" label="Tags" hint="Type a tag and press Enter. They go on every contact made." />
          <FormSwitch name="passOn" label="Also pass them on as leads" hint="Needs an email address or a phone number." />
        </>
      )}
      {action === 'leave' && <FormText name="note" label="Why" hint="Optional. It is kept with them." multiline minRows={2} />}
      {action === 'owner' && <FormText name="owner" label="Email address of who looks after them" hint="Leave it empty for nobody." />}
    </FormDialog>
  );
}

function EditDialog({ contact, onClose, onDone }: Readonly<{ contact: FoundContact; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(foundEditSchema, {
    defaultValues: { name: contact.name, email: contact.email, phone: contact.phone, company: contact.company, city: contact.city, website: contact.website, owner: contact.owner },
    onSubmit: async (values) => {
      await editFound(org.slug, contact.id, values);
      onDone();
    },
  });
  return (
    <FormDialog title={`Edit ${contact.name}`} description="Fill in what you found out. Nothing is made a contact until you say yes." maxWidth="md" onClose={onClose} form={form}>
      <FormText name="name" label="Name" />
      <MoreFields title={t('Contact')} defaultExpanded={Boolean(contact.email || contact.phone)}>
        <Stack spacing={2.5}>
          <Box sx={two}>
            <FormText name="email" label="Email" />
            <FormText name="phone" label="Phone" />
          </Box>
          <FormText name="website" label="Website" />
        </Stack>
      </MoreFields>
      <MoreFields title={t('Company')}>
        <Box sx={two}>
          <FormText name="company" label="Company" />
          <FormText name="city" label="City" />
        </Box>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <FormText name="owner" label="Looked after by" hint="An email address, or empty for nobody." />
      </MoreFields>
    </FormDialog>
  );
}
