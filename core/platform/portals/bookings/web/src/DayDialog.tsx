/** One day of a service on the calendar: its free times, closing some of them for visitors, and hours that differ only on that day. */
import { Form, FormRows, FormSubmit, FormText, FormTime, notifySuccess, rules, useApi, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Block, DayPage, Span } from './api.ts';
import { act, dayText, Line, Lines, Loaded, people, send, Side, span, useDesk, wall } from './common.tsx';
import { kept, shown, spanFields } from './setup/HoursEditor.tsx';

type Owner = DayPage['hours'][number];

const spoken = (spans: readonly Span[]): string => spans.map((s) => `${s.from} – ${shown(s).until}`).join(', ') || 'Closed';

const daySchema = y.object({ spans: y.array(y.object(spanFields)).required(), note: rules.text(200) });

/** The hours of one person, place or of everyone, on this day only. */
function HoursOfDay({ day, owner, onDone }: Readonly<{ day: string; owner: Owner; onDone: () => void }>) {
  const { api } = useDesk();
  const form = useSchemaForm(daySchema, {
    defaultValues: { spans: owner.spans.map(shown), note: owner.note ?? '' },
    onSubmit: async ({ spans, note }) => {
      await send('PUT', api(`hours/${owner.owner}/days/${day}`), { spans: spans.map(kept), note });
      notifySuccess('The hours of this day are saved.');
      onDone();
    },
  });
  return (
    <Form form={form} label={`Hours of ${owner.name}`}>
      <FormRows name="spans" label="Hours" addLabel="Add hours" max={10} newRow={() => ({ from: '09:00', until: '17:00' })}>
        {(nameOf) => <Side><FormTime name={nameOf('from')} label="From" required /><FormTime name={nameOf('until')} label="Until" required hint="00:00 is midnight." /></Side>}
      </FormRows>
      <FormText name="note" label="Why" hint="Without any hours it is closed on this day." />
      <div><FormSubmit>Save for this day</FormSubmit></div>
    </Form>
  );
}

function Day({ page, service, reload }: Readonly<{ page: DayPage; service: string; reload: () => void }>) {
  const { api } = useDesk();
  const { day, timeZone: zone } = page;
  const [whom, setWhom] = useState('');
  const [note, setNote] = useState('');
  const [changing, setChanging] = useState('');
  const close = (from: string, until: string) => void act(async () => { await send('POST', api('blocks'), { service, things: whom ? [whom] : [], from, until, note }); reload(); }, 'It is closed for visitors.');
  const open = (b: Block) => void act(async () => { await send('POST', api(`blocks/${b.id}/remove`)); reload(); }, 'It is open again.');
  const usual = (o: Owner) => void act(async () => { await send('PUT', api(`hours/${o.owner}/days/${day}`), { spans: null }); reload(); }, 'The usual hours count again.');
  const next = new Date(Date.parse(`${day}T00:00:00Z`) + 86_400_000).toISOString().slice(0, 10);
  return (
    <Stack spacing={3} sx={{ pt: 1 }}>
      {page.holiday && <Alert severity="info">This is a day off.</Alert>}
      <Typography variant="body2" color="text.secondary">What you close here cannot be booked by visitors. Bookings that were made stay, and your team can still book it.</Typography>
      <Side>
        {page.things.length > 1 && (
          <TextField select label="Close for" value={whom} onChange={(e) => setWhom(e.target.value)} slotProps={{ inputLabel: { shrink: true }, select: { displayEmpty: true } }}>
            <MenuItem value="">All of them</MenuItem>
            {page.things.map((t) => <MenuItem key={t.id} value={t.id}>{t.name}</MenuItem>)}
          </TextField>
        )}
        <TextField label="Why it is closed" value={note} onChange={(e) => setNote(e.target.value)} slotProps={{ htmlInput: { maxLength: 200 } }} helperText="Only your team sees it." />
      </Side>
      <Lines title="Free times" empty="Visitors can book nothing on this day.">
        {page.slots.map((s) => {
          const at = span(s.start, s.end, zone);
          return <Line key={s.start} main={at} detail={`room for ${people(s.left)}`} end={<Button color="inherit" variant="outlined" aria-label={`Close ${at}`} onClick={() => close(wall(s.start, zone), wall(s.end, zone))}>Close</Button>} />;
        })}
      </Lines>
      <div><Button color="inherit" variant="outlined" onClick={() => close(`${day}T00:00`, `${next}T00:00`)}>Close the whole day</Button></div>
      {page.blocks.length > 0 && (
        <Lines title="Closed for visitors" empty="">
          {page.blocks.map((b) => <Line key={b.id} main={`${b.name}, ${span(b.startsAt, b.endsAt, b.timeZone)}`} detail={[b.note, b.by].filter(Boolean).join(' · ')} end={<Button color="inherit" aria-label={`Open ${b.name} again`} onClick={() => open(b)}>Open again</Button>} />)}
        </Lines>
      )}
      <Lines title="Hours on this day" empty="">
        {page.hours.map((o) => (
          <Line
            key={o.owner} main={o.name} detail={[spoken(o.spans), o.special ? 'only on this day' : 'as every week', o.note].filter(Boolean).join(' · ')}
            end={(
              <>
                {o.special && <Button color="inherit" aria-label={`${o.name}: as usual`} onClick={() => usual(o)}>As usual</Button>}
                <Button color="inherit" variant="outlined" aria-label={`Change the hours of ${o.name}`} onClick={() => setChanging(changing === o.owner ? '' : o.owner)}>Change</Button>
              </>
            )}
          />
        ))}
      </Lines>
      {page.hours.filter((o) => o.owner === changing).map((o) => <HoursOfDay key={o.owner} day={day} owner={o} onDone={() => { setChanging(''); reload(); }} />)}
      <Typography variant="caption" color="text.secondary">Times as the clock shows them in {zone}.</Typography>
    </Stack>
  );
}

export function DayDialog({ service, resource, day, onClose, onChange }: Readonly<{ service: string; resource: string; day: string; onClose: () => void; onChange: () => void }>) {
  const { api } = useDesk();
  const state = useApi<DayPage>(api('calendar/day', { service, day, resource }));
  return (
    <Dialog open onClose={onClose} maxWidth="sm" fullWidth aria-labelledby="day-title">
      <DialogTitle id="day-title">{dayText(day)}</DialogTitle>
      <DialogContent><Loaded state={state}>{(page) => <Day page={page} service={service} reload={() => { state.reload(); onChange(); }} />}</Loaded></DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>Done</Button></DialogActions>
    </Dialog>
  );
}
