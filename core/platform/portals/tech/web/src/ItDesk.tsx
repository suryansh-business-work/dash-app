/** The IT desk: what waits, who starts and who leaves, what ends soon and what it all costs; and the page of one person. */
import {
  act, formatDate, formatDateTime, formatValue, KeyValues, Line, Lines, Loaded, Page, Picker, Rows, send, Side, StatusChip, useApi, useConfirm, useDesk, usePortal,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { type Desk, daysText, ENDS, type Holding, hoursText, itPath, type PersonPage, type RequestLine, STATES, useModule, usePeople } from './it.ts';
import { BackForm } from './ItForms.tsx';
import { HoldingLine, RequestDrawer } from './ItLists.tsx';

const State = ({ value }: Readonly<{ value: string }>) => <StatusChip label={STATES[value]!.label} tone={STATES[value]!.tone} />;
const money = (n: number, currency: string) => formatValue(n, 'currency', currency.toUpperCase());

/** What is done for a person who starts or leaves, after a question when it takes something away. */
function useOnePress(reload: () => void) {
  const { org } = usePortal();
  const confirm = useConfirm();
  return {
    provide: (email: string) => act(() => send('POST', itPath(org.slug, 'joiners'), { email }), 'The requests are made and approved.').then(reload),
    takeAll: async (email: string) => {
      const sure = await confirm({
        title: `Take all access from ${email}?`, message: 'Every seat and access ends here, and open requests are taken back. Devices stay on the list until they are back. Take the access away in the applications too, and suspend the person in the Admin portal.',
        confirmLabel: 'Take it all', destructive: true,
      });
      if (sure) await act(() => send('POST', itPath(org.slug, 'leavers'), { email }), 'All access is taken back.').then(reload);
    },
  };
}

const or = (text: string) => text || '—';
const names = (all: Array<{ title: string }>) => all.map((h) => h.title).join(', ');

function DeskView({ desk: d, reload }: Readonly<{ desk: Desk; reload: () => void }>) {
  const { open } = useDesk('it-desk');
  const { provide, takeAll } = useOnePress(reload);
  const [request, setRequest] = useState<RequestLine | null>(null);
  const status = useModule('it-assets').fields.find((f) => f.key === 'status')!;
  const person = (email: string) => open('it-people', `?person=${encodeURIComponent(email)}`);
  return (
    <>
      <Lines title="Waiting" empty="Nothing waits.">
        {d.waiting.map((r) => (
          <Line
            key={r.id} main={<>{r.title} <State value={r.status} /> {r.urgent && <StatusChip label="Emergency" tone="bad" />}</>} detail={`${r.by} · ${formatDateTime(r.at)}`}
            end={<Button color="inherit" size="small" onClick={() => setRequest(r)}>Open</Button>}
          />
        ))}
      </Lines>
      <Side>
        <Lines title="New people" empty="Nobody starts soon. New people come from HR.">
          {d.joiners.map((p) => (
            <Line
              key={p.email} main={<Button color="inherit" size="small" onClick={() => person(p.email)}>{p.name}</Button>}
              detail={[p.jobTitle, p.joins && `starts ${formatDate(p.joins)}`, p.holds.length > 0 && `has ${names(p.holds)}`, p.missing.length > 0 && `misses ${p.missing.join(', ')}`].filter(Boolean).join(' · ')}
              end={p.missing.length > 0 && d.canManage && <Button color="inherit" size="small" onClick={() => void provide(p.email)}>Ask for all of it</Button>}
            />
          ))}
        </Lines>
        <Lines title="People who leave" empty="Nobody leaves soon.">
          {d.leavers.map((p) => (
            <Line
              key={p.email} main={<Button color="inherit" size="small" onClick={() => person(p.email)}>{p.name}</Button>}
              detail={[p.leaves && `last day ${formatDate(p.leaves)}`, p.holds.length > 0 ? `still has ${names(p.holds)}` : 'has given everything back'].filter(Boolean).join(' · ')}
              end={d.canManage && p.holds.some((h) => h.kind !== 'device') && <Button color="error" size="small" onClick={() => void takeAll(p.email)}>Take all access</Button>}
            />
          ))}
        </Lines>
      </Side>
      <Lines title={`Ends within ${d.warnDays} days`} empty="Nothing ends soon.">
        {d.ending.map((e) => (
          <Line
            key={`${e.kind}:${e.id}`} main={<>{e.name} <StatusChip label={daysText(e.daysLeft)} tone={e.daysLeft < 0 ? 'bad' : 'warn'} /></>}
            detail={[ENDS[e.kind], formatDate(e.on), e.owner, e.note].filter(Boolean).join(' · ')}
            end={<Button color="inherit" size="small" onClick={() => open(e.module)}>Open the list</Button>}
          />
        ))}
      </Lines>
      <Side>
        <Lines title="What it costs a month" empty="Write prices on licences and cloud resources to see what they cost.">
          {[
            ...d.costs.months.map((c) => <Line key={c.currency} main={<Typography component="span" variant="h6">{money(c.cost, c.currency)}</Typography>} detail="All licences and cloud resources" />),
            ...d.costs.vendors.map((c) => <Line key={`${c.vendor}:${c.currency}`} main={c.vendor} end={money(c.cost, c.currency)} />),
          ]}
        </Lines>
        <Lines title="Devices" empty="No devices yet.">
          {Object.entries(d.figures.devices).map(([key, n]) => <Line key={key} main={status.options!.find((o) => o.value === key)!.label} end={n} />)}
        </Lines>
      </Side>
      <Lines title={`Repairs in the last ${d.figures.days} days`} empty="No incidents in this time.">
        {d.figures.repairs.map((r) => <Line key={r.severity} main={`${r.severity.toUpperCase()}: ${r.count}`} detail={`Fixed after ${hoursText(r.hours)} on average`} />)}
      </Lines>
      <Typography variant="body2" color="text.secondary">Access asked for is there after {hoursText(d.figures.accessHours)} on average.</Typography>
      <RequestDrawer open={request} changed={reload} onClose={() => setRequest(null)} />
    </>
  );
}

export function ItDesk({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const state = useApi<Desk>(itPath(org.slug, 'desk'));
  return (
    <Page title={title} description="What waits for a decision, who starts and who leaves, what ends soon and what it costs. Settings says who gets the reminders.">
      <Loaded state={state}>{(desk) => <DeskView desk={desk} reload={state.reload} />}</Loaded>
    </Page>
  );
}

function OnePerson({ email }: Readonly<{ email: string }>) {
  const { org } = usePortal();
  const state = useApi<PersonPage>(itPath(org.slug, `person?email=${encodeURIComponent(email)}`));
  const [back, setBack] = useState<Holding | null>(null);
  const [request, setRequest] = useState<RequestLine | null>(null);
  const { provide, takeAll } = useOnePress(state.reload);
  const { open } = useDesk('it-people');
  return (
    <Loaded state={state}>
      {(d) => {
        const held = d.holdings.filter((h) => !h.values.endedAt);
        return (
          <>
            {d.about && (
              <KeyValues
                items={[['Name', d.about.name], ['Email', d.email], ['Job', or(d.about.jobTitle)], ['Department', or(d.about.department)], ['First day', or(formatDate(d.about.joins))], ['Last day', or(formatDate(d.about.leaves))]]}
              />
            )}
            <Lines
              title="Has now" empty="Nothing."
              action={d.canManage && held.some((h) => h.values.kind !== 'device') && <Button color="error" size="small" onClick={() => void takeAll(d.email)}>Take all access</Button>}
            >
              {held.map((h) => <HoldingLine key={h.id} holding={h} by="title" onBack={h.values.kind !== 'access' || d.canManage ? () => setBack(h) : undefined} />)}
            </Lines>
            {d.missing.length > 0 && (
              <Lines title="Misses" empty="" action={d.canManage && <Button color="inherit" size="small" onClick={() => void provide(d.email)}>Ask for all of it</Button>}>
                {d.missing.map((name) => <Line key={name} main={name} detail="Every new person gets it" />)}
              </Lines>
            )}
            <Lines title="Had before" empty="Nothing.">{d.holdings.filter((h) => h.values.endedAt).map((h) => <HoldingLine key={h.id} holding={h} by="title" />)}</Lines>
            <Lines title="Requests" empty="No requests.">
              {d.requests.map((r) => <Line key={r.id} main={<>{r.title} <State value={r.status} /></>} detail={formatDateTime(r.at)} end={<Button color="inherit" size="small" onClick={() => setRequest(r)}>Open</Button>} />)}
            </Lines>
            <Rows
              label="Issues they reported" empty="They reported no issues." rows={d.issues} id={(i) => i.id} onOpen={() => open('issues')}
              columns={[{ label: 'Issue they reported', cell: (i) => i.title }, { label: 'State', cell: (i) => i.status }]}
            />
            {back && <BackForm holding={back} onDone={() => { setBack(null); state.reload(); }} onClose={() => setBack(null)} />}
            <RequestDrawer open={request} changed={state.reload} onClose={() => setRequest(null)} />
          </>
        );
      }}
    </Loaded>
  );
}

export function ItPeople({ title }: Readonly<{ title: string }>) {
  const people = usePeople();
  const { query, go } = useDesk('it-people');
  const who = query.get('person') ?? '';
  // A person nobody knows by name yet can still be opened by a link.
  const options = who === '' || people.some((p) => p.value === who) ? people : [...people, { value: who, label: who }];
  return (
    <Page title={title} description="Everything one person has: devices, seats, access and what they asked for.">
      <Picker label="Person" value={who} options={options} none="Choose a person" onChange={(v) => go(v && `?person=${encodeURIComponent(v)}`)} />
      {who && <OnePerson key={who} email={who} />}
    </Page>
  );
}
