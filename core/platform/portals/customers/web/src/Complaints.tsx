/** Complaints: low stars, what guests told privately and what the team heard, the first due on top, each with an owner. */
import {
  act, dayOf, FormDate, FormDialog, FormPhone, FormSelect, FormStaff, FormText, Line, Lines, Page, refTitle, rules, send, Side, StatusChip, UrlTabs, useChoices, useDesk, useOptions, useSchemaForm, y, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Choice, Everything, useInStatus } from './common.tsx';
import { words } from './CustomerActions.tsx';

type Done = Readonly<{ onDone: () => void; onClose: () => void }>;
const ENDED = ['solved', 'closed'];

export const complaintSchema = y.object({
  status: y.string().required(), owner: y.string().default(''), due: rules.day().required('Choose the day.'),
  outcome: words(2000).default('').when('status', { is: (s: string) => ENDED.includes(s), then: (s) => s.required('Write what was done.') }),
});
export const heardSchema = y.object({ place: y.string().required('Choose the place.'), text: words(2000).required('Write what happened.'), name: words(100).default(''), phone: rules.phone() });

function Care({ complaint, onDone, onClose }: Done & { complaint: PortalRecord }) {
  const { api } = useDesk('complaints');
  const { options } = useChoices('complaints', 'status');
  const v = complaint.values;
  const said = (key: string) => String(v[key] ?? '');
  const form = useSchemaForm(complaintSchema, {
    defaultValues: { status: said('status'), owner: said('owner'), due: said('due'), outcome: said('outcome') },
    onSubmit: async (values) => { if (await act(() => send('POST', api(`complaints/${complaint.id}`), values), 'Saved.')) { onDone(); onClose(); } },
  });
  return (
    <FormDialog title={said('title')} description={[refTitle(complaint, 'place'), said('name'), said('phone'), said('email')].filter(Boolean).join(' · ')} form={form} onClose={onClose}>
      <Typography sx={{ whiteSpace: 'pre-line' }}>{said('text')}</Typography>
      <Side>
        <FormSelect name="status" label="Status" options={options} />
        <FormDate name="due" label="Due" required />
      </Side>
      <FormStaff name="owner" label="Taken care of by" hint="They hear about it by email." />
      <FormText name="outcome" label="What was done" multiline minRows={3} hint="Needed to solve or close it." />
    </FormDialog>
  );
}

function Heard({ onDone, onClose }: Done) {
  const { api } = useDesk('complaints');
  const places = useOptions('places');
  const form = useSchemaForm(heardSchema, {
    defaultValues: { place: '', text: '', name: '', phone: '' },
    onSubmit: async (v) => { if (await act(() => send('POST', api('complaints'), v), 'Complaint saved.')) { onDone(); onClose(); } },
  });
  return (
    <FormDialog title="Write down a complaint" form={form} onClose={onClose}>
      <FormSelect name="place" label="Place" required options={places} />
      <FormText name="text" label="What happened" required multiline minRows={3} />
      <Side><FormText name="name" label="Who complained" /><FormPhone name="phone" label="Phone" /></Side>
    </FormDialog>
  );
}

function Open() {
  const fresh = useInStatus('complaints', 'new', 'due');
  const working = useInStatus('complaints', 'working', 'due');
  const [chosen, setChosen] = useState<PortalRecord | 'heard' | null>(null);
  const today = dayOf(new Date());
  const items = [...fresh.items, ...working.items].sort((a, b) => String(a.values.due).localeCompare(String(b.values.due)));
  const dialog = { onDone: () => { fresh.reload(); working.reload(); }, onClose: () => setChosen(null) };
  return (
    <>
      <Lines title="To solve" empty="No complaint is open." action={<Button variant="contained" onClick={() => setChosen('heard')}>Write one down</Button>}>
        {items.map((c) => (
          <Line
            key={c.id} main={String(c.values.title)} detail={[refTitle(c, 'place'), c.values.rating && `${String(c.values.rating)} of 5`, c.values.owner || 'Nobody takes care of it', `due ${String(c.values.due)}`].filter(Boolean).join(' · ')}
            end={<>
              {String(c.values.due) < today && <StatusChip label="Late" tone="bad" />}
              <Choice module="complaints" value={c.values.status} />
              <Button size="small" variant="outlined" aria-label={`Open ${String(c.values.title)}`} onClick={() => setChosen(c)}>Open</Button>
            </>}
          />
        ))}
      </Lines>
      {chosen === 'heard' ? <Heard {...dialog} /> : chosen && <Care complaint={chosen} {...dialog} />}
    </>
  );
}

export function Complaints({ title }: Readonly<{ title: string }>) {
  return (
    <Page title={title}>
      <UrlTabs label="Complaints" items={[{ value: 'open', label: 'To solve', content: <Open /> }, { value: 'all', label: 'All complaints', content: <Everything module="complaints" title="All complaints" /> }]} />
    </Page>
  );
}
