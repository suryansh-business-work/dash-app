/** One delivery: its stops, who brings it, and what the team can do for the rider. */
import {
  act, Card, formatMoney, Form, FormDialog, FormSelect, FormSubmit, FormText, KeyValues, Loaded, moment, Page, refTitle, Rows, rules, send, Side, StatusChip, useApi, useDesk, useOptions, usePolling, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { JobPage, Stop } from './api.ts';
import { Choice, DoneDialog, FailDialog, num, text, wayTo, type Finish } from './common.tsx';

const WAITING = ['new', 'offered', 'assigned'];
type Does = (what: string, body: object, done: string) => Promise<boolean>;
type Part = Readonly<{ page: JobPage; does: Does }>;

export const assignSchema = y.object({ rider: y.string().required('Choose the rider.') });
export const cancelSchema = y.object({ why: rules.text(200) });

function Assign({ page, does }: Part) {
  const riders = useOptions('riders', 'name', { active: 'true' });
  const v = page.job.values;
  const form = useSchemaForm(assignSchema, { defaultValues: { rider: String(v.rider ?? '') }, onSubmit: async (r) => { await does('assign', r, 'The rider has it now.'); } });
  return (
    <Form form={form} label="Rider">
      <FormSelect name="rider" label="Rider" required options={riders} />
      <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }}>
        <FormSubmit>Give it to them</FormSubmit>
        {v.status === 'new' && <Button color="inherit" variant="outlined" onClick={() => void does('offer', {}, 'The nearest free rider is asked.')}>Ask the nearest</Button>}
        {v.status === 'assigned' && <Button color="inherit" onClick={() => void does('assign', {}, 'It has no rider now.')}>Take it back</Button>}
      </Box>
    </Form>
  );
}

function CancelDialog({ does, onClose }: Readonly<{ does: Does; onClose: () => void }>) {
  const form = useSchemaForm(cancelSchema, { defaultValues: { why: '' }, onSubmit: async (v) => { if (await does('cancel', v, 'It is called off.')) onClose(); } });
  return <FormDialog title="Call this delivery off?" form={form} submitLabel="Call it off" danger onClose={onClose}><FormText name="why" label="Why" /></FormDialog>;
}

function StopCard({ stop, live, finish }: Readonly<{ stop: Stop; live: boolean; finish: Finish }>) {
  const [ask, setAsk] = useState<'' | 'done' | 'failed'>('');
  const v = stop.values;
  const pickup = v.kind === 'pickup';
  const open = live && ['waiting', 'arrived'].includes(text(stop, 'status'));
  const done = () => { if (pickup) void finish(stop, { status: 'done' }, 'It is picked up.'); else setAsk('done'); };
  return (
    <Card title={`${pickup ? 'Pick up at' : 'Deliver to'} ${text(stop, 'name')}`} action={<Choice module="stops" value={v.status} />}>
      <KeyValues items={[
        ['Address', <Link key="way" href={wayTo(stop)} target="_blank" rel="noreferrer">{text(stop, 'address')}</Link>], ['Phone', text(stop, 'phone')], ['Note', text(stop, 'note')],
        ...(pickup ? [] : [['To collect', formatMoney(num(stop, 'cod'))], ['Code', stop.code ?? ''], ['Taken by', text(stop, 'receivedBy')]] as Array<[string, string]>),
        ...(v.doneAt ? [['Finished', moment(text(stop, 'doneAt'))]] as Array<[string, string]> : []), ...(v.why ? [['Why', text(stop, 'why')]] as Array<[string, string]> : []),
      ]} />
      {open && <Stack direction="row" spacing={1} sx={{ mt: 2 }}><Button variant="outlined" onClick={done}>{pickup ? 'It is picked up' : 'It is delivered'}</Button><Button color="error" onClick={() => setAsk('failed')}>It failed</Button></Stack>}
      {ask === 'done' && <DoneDialog stop={stop} proof="none" finish={finish} onClose={() => setAsk('')} />}
      {ask === 'failed' && <FailDialog stop={stop} finish={finish} onClose={() => setAsk('')} />}
    </Card>
  );
}

function One({ page, reload }: Readonly<{ page: JobPage; reload: () => void }>) {
  const { api, boss, go } = useDesk('jobs');
  const [off, setOff] = useState(false);
  const { job, stops, offers } = page;
  const v = job.values;
  const status = text(job, 'status');
  const post = async (path: string, body: object, done: string) => {
    const worked = await act(() => send('POST', api(path), body), done);
    if (worked) reload();
    return worked;
  };
  const does: Does = (what, body, done) => post(`jobs/${job.id}/${what}`, body, done);
  const finish: Finish = (stop, body, done) => post(`stops/${stop.id}`, body, done);
  const riding = ['assigned', 'picked-up'].includes(status);
  return (
    <Page
      title={`Delivery ${text(job, 'number')}`} description={[text(job, 'reference'), text(job, 'customerName'), moment(job.createdAt)].filter(Boolean).join(', ')}
      actions={
        <>
          <Button color="inherit" onClick={() => go('')}>All deliveries</Button>
          {status === 'failed' && stops.length > 0 && <Button variant="contained" onClick={() => void does('again', {}, 'It goes out again.')}>Send it again</Button>}
          {(WAITING.includes(status) || (boss && status === 'picked-up')) && <Button color="error" onClick={() => setOff(true)}>Call it off</Button>}
        </>
      }
    >
      <Stack direction="row" spacing={1}><Choice value={status} />{v.late === true && <StatusChip label="Late" tone="bad" />}{v.ready === false && <StatusChip label="Not packed yet" tone="warn" />}</Stack>
      {v.why ? <Typography>{text(job, 'why')}</Typography> : null}
      <Side>
        <Stack spacing={2}>{stops.map((s) => <StopCard key={s.id} stop={s} live={riding} finish={finish} />)}</Stack>
        <Stack spacing={2}>
          {WAITING.includes(status) && <Card title="Who brings it"><Assign key={status} page={page} does={does} /></Card>}
          <Card title="The delivery">
            <KeyValues items={[
              ['Rider', [text(job, 'riderName'), text(job, 'riderPhone')].filter(Boolean).join(', ')], ['Zone', refTitle(job, 'zone')], ['Distance', `${num(job, 'km')} km`], ['Fee', formatMoney(num(job, 'price'))],
              ['To collect', formatMoney(num(job, 'cod'))], ['Collected', formatMoney(num(job, 'collected'))], ['Due', v.dueAt ? moment(text(job, 'dueAt')) : ''], ['Note', text(job, 'note')],
              ['Customer’s page', v.trackUrl ? <Link key="track" href={text(job, 'trackUrl')} target="_blank" rel="noreferrer">Open it</Link> : ''], ['Rated', v.rating ? `${num(job, 'rating')} of 5 ${text(job, 'ratingNote')}` : ''],
            ]} />
          </Card>
          <Card title="Who was asked">
            <Rows
              label="Who was asked" empty="Nobody yet." rows={offers} id={(o) => o.id}
              columns={[{ label: 'Rider', cell: (o) => refTitle(o, 'rider') }, { label: 'Answer', cell: (o) => <Choice module="offers" value={o.values.status} /> }, { label: 'Earns', cell: (o) => formatMoney(num(o, 'pay')), end: true }]}
            />
          </Card>
        </Stack>
      </Side>
      {off && <CancelDialog does={does} onClose={() => setOff(false)} />}
    </Page>
  );
}

export function JobView({ id }: Readonly<{ id: string }>) {
  const state = useApi<JobPage>(useDesk('jobs').api(`jobs/${id}`));
  usePolling(state.reload, { intervalMs: 15_000 });
  return <Loaded state={state}>{(page) => <One page={page} reload={state.reload} />}</Loaded>;
}
