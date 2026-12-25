/** Customers: everyone, and one with who they are, their timeline, points, vouchers, feedback and the apps they are signed in to. */
import {
  act, Card, Form, formatMoney, FormRecordInput, KeyValues, Line, Lines, Loaded, moment, Page, Rows, send, Side, Stat, UrlTabs, useApi, useConfirm, useDesk, useSchemaForm, useWatch, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useEffect } from 'react';
import type { CustomerPage } from './api.ts';
import { Choice, CUSTOMER, Everything, text } from './common.tsx';
import { CustomerActions } from './CustomerActions.tsx';

const when = (v: unknown): string => (v ? moment(String(v)) : '—');
const yes = (v: unknown): string => (v === false ? 'No' : 'Yes');

function One({ id }: Readonly<{ id: string }>) {
  const { api } = useDesk('customers');
  const confirm = useConfirm();
  const state = useApi<CustomerPage>(api(`people/${id}`));
  const signOut = async (signIn: string) => {
    const sure = await confirm({ title: 'Sign this device out?', message: 'The customer signs in again with a code.', confirmLabel: 'Sign out', destructive: true });
    if (sure && await act(() => send('POST', api(`sign-ins/${signIn}/end`)), 'Signed out.')) state.reload();
  };
  return (
    <Loaded state={state}>
      {({ customer: { values: c }, activity, points, vouchers, feedback, signIns }) => (
        <Stack spacing={2}>
          <CustomerActions id={id} name={String(c.name)} points={Number(c.points)} onDone={state.reload} />
          <Side columns={4}>
            <Stat label="Visits" value={text(c.visits)} />
            <Stat label="Spent" value={formatMoney(Number(c.spent))} />
            <Stat label="Points" value={text(c.points)} />
            <Stat label="Rating" value={c.rating == null ? '—' : `${String(c.rating)} of 5`} />
          </Side>
          <Side>
            <Card title={String(c.name)}>
              <KeyValues items={[
                ['Phone', text(c.phone)], ['Email', text(c.email)], ['Birthday', text(c.birthday)], ['City', text(c.city)], ['Note', text(c.note)], ['Gets offers', yes(c.marketing)], ['Why fewer messages', text(c.optOut)], ['Contact person', text(c.contactPerson)],
                ['First seen', when(c.firstSeen)], ['Last seen', when(c.lastSeen)],
              ]} />
            </Card>
            <Lines title="Timeline" empty="Nothing yet. Orders, visits and bookings show here by themselves.">
              {activity.map(({ id: key, values: a }) => (
                <Line
                  key={key} main={String(a.title)} detail={[when(a.at), a.status].filter(Boolean).join(', ')}
                  end={<>{Number(a.amount) > 0 && formatMoney(Number(a.amount))}<Choice module="activity" field="portal" value={a.portal} /></>}
                />
              ))}
            </Lines>
          </Side>
          <Side>
            <Card title="Points">
              <Rows
                label="Points" empty="No points yet." rows={points} id={(p) => p.id}
                columns={[
                  { label: 'When', cell: (p) => moment(p.createdAt) }, { label: 'For', cell: (p) => String(p.values.label) }, { label: 'Points', cell: (p) => String(p.values.points), end: true },
                  { label: 'Then had', cell: (p) => String(p.values.balance), end: true },
                ]}
              />
            </Card>
            <Card title="Vouchers">
              <Rows
                label="Vouchers" empty="No vouchers yet." rows={vouchers} id={(v) => v.id}
                columns={[
                  { label: 'Code', cell: (v) => String(v.values.code) }, { label: 'Reward', cell: (v) => String(v.values.what) }, { label: 'Until', cell: (v) => String(v.values.until) },
                  { label: 'Status', cell: (v) => <Choice module="vouchers" value={v.values.status} /> },
                ]}
              />
            </Card>
          </Side>
          <Side>
            <Lines title="Feedback" empty="No feedback yet.">
              {feedback.map(({ id: key, values: f }) => (
                <Line key={key} main={`${String(f.rating)} of 5`} detail={[f.comment, f.reply && `Answer: ${String(f.reply)}`].filter(Boolean).join(' · ')} end={<Choice module="feedback" value={f.status} />} />
              ))}
            </Lines>
            <Lines title="Signed in to" empty="Not signed in to an app.">
              {signIns.map(({ id: key, values: s }) => (
                <Line
                  key={key} main={String(s.app)} detail={`${text(s.device)}, until ${when(s.until)}`}
                  end={s.status === 'active' ? <Button size="small" color="error" onClick={() => void signOut(key)}>Sign out</Button> : <Choice module="sign-ins" value={s.status} />}
                />
              ))}
            </Lines>
          </Side>
        </Stack>
      )}
    </Loaded>
  );
}

function Find() {
  const { query, go } = useDesk('customers');
  const shown = query.get('customer') ?? '';
  const form = useSchemaForm(y.object({ customer: y.string().default('') }), { defaultValues: { customer: shown } });
  const customer = String(useWatch({ control: form.control, name: 'customer' }));
  useEffect(() => { if (customer !== shown) go(customer && `?customer=${customer}`); }, [customer]);
  return (
    <Stack spacing={2}>
      <Form form={form} label="Find a customer"><FormRecordInput field={{ ...CUSTOMER, required: false }} /></Form>
      {shown && <One key={shown} id={shown} />}
    </Stack>
  );
}

export function Customers({ title }: Readonly<{ title: string }>) {
  return (
    <Page title={title} description="One record for each phone number, fed by every portal the customer uses.">
      <UrlTabs label="Customers" items={[{ value: 'one', label: 'One customer', content: <Find /> }, { value: 'all', label: 'All customers', content: <Everything module="customers" title="All customers" /> }]} />
    </Page>
  );
}
