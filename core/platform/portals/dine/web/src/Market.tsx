/** The DashApp food app: what came through it in a month and what DashApp earns of it. DashApp's own people also set the percent and see every business. */
import {
  act, Card, dates, Form, formatMoney, FormNumber, FormSubmit, Loaded, moment, Page, Picker, Rows, send, Side, Stat, useApi, useDesk, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Typography from '@mui/material/Typography';
import type { MarketStatement, MarketTerms, MarketTotals } from './api.ts';

const some = 'Use 0 to 100.';
export const termsSchema = y.object({ percent: y.number().min(0, some).max(100, some).required(some) });

function Terms({ terms, save }: Readonly<{ terms: MarketTerms; save: (percent: number) => Promise<void> }>) {
  const form = useSchemaForm(termsSchema, { defaultValues: { percent: String(terms.percent) }, onSubmit: ({ percent }) => save(Number(percent)) });
  return (
    <Form form={form} label="DashApp's commission">
      <Side><FormNumber name="percent" label="Percent of what guests pay for the food" required hint="For every business. Orders that were made keep theirs." /></Side>
      <FormSubmit />
    </Form>
  );
}

/** For DashApp's platform admins alone. */
function Everyone({ month }: Readonly<{ month: string }>) {
  const { api } = useDesk('market');
  const terms = useApi<MarketTerms>(api('market'));
  const totals = useApi<MarketTotals>(api('market/totals', { month }));
  const save = async (percent: number) => { if (await act(() => send('PUT', api('market'), { percent }), 'Saved.')) terms.reload(); };
  return (
    <>
      <Card title="DashApp's commission"><Loaded state={terms}>{(t) => <Terms key={t.savedAt} terms={t} save={save} />}</Loaded></Card>
      <Card title="Every business">
        <Loaded state={totals}>
          {({ organizations }) => (
            <Rows
              label="Every business" empty="Nothing was ordered in this month." rows={organizations} id={(o) => o.org}
              columns={[
                { label: 'Business', cell: (o) => o.name }, { label: 'Orders', cell: (o) => String(o.orders), end: true },
                { label: 'Sales', cell: (o) => formatMoney(o.sales, o.currency), end: true }, { label: 'Commission', cell: (o) => formatMoney(o.commission, o.currency), end: true },
              ]}
            />
          )}
        </Loaded>
      </Card>
    </>
  );
}

function Statement({ month }: Readonly<{ month: string }>) {
  const { api, open } = useDesk('market');
  const state = useApi<MarketStatement>(api('market/statement', { month }));
  return (
    <Loaded state={state}>
      {(s) => (
        <>
          <Side columns={3}>
            <Stat label="Orders" value={s.orders} />
            <Stat label="Sales" value={formatMoney(s.sales, s.currency)} hint="Without tax, packing and delivery." />
            <Stat label="DashApp's commission" value={formatMoney(s.commission, s.currency)} />
          </Side>
          <Card title="Orders">
            <Rows
              label="Orders" empty="Nothing was ordered in this month." rows={s.rows} id={(o) => o.id} onOpen={(o) => open('orders', `/${o.id}`)}
              columns={[
                { label: 'Number', cell: (o) => o.number }, { label: 'Completed', cell: (o) => moment(o.closedAt) }, { label: 'Sales', cell: (o) => formatMoney(o.sales, s.currency), end: true },
                { label: 'Percent', cell: (o) => `${o.percent}%`, end: true }, { label: 'Commission', cell: (o) => formatMoney(o.commission, s.currency), end: true },
              ]}
            />
            {s.orders > s.rows.length && <Typography variant="body2" color="text.secondary" sx={{ mt: 1.5 }}>Only the newest orders are listed; the sums have all of them.</Typography>}
          </Card>
        </>
      )}
    </Loaded>
  );
}

export function Market({ title }: Readonly<{ title: string }>) {
  const { boss, query, go } = useDesk('market');
  const { session } = usePortal();
  const now = dates.monthOf(dates.todayKey());
  const month = query.get('month') ?? now;
  if (!boss) return <Page title={title}><Alert severity="info">Only owners and admins see this.</Alert></Page>;
  const months = Array.from({ length: 12 }, (_, i) => dates.shiftMonth(now, -i)).map((m) => ({ value: m, label: dates.formatMonth(m) }));
  return (
    <Page
      title={title} description="Orders from the DashApp food app, where guests find many restaurants. Turn on “Show in the DashApp food app” on a restaurant to be there. Guests pay you as always."
      actions={<Picker label="Month" value={month} options={months} onChange={(m) => go(`?month=${m}`)} />}
    >
      <Statement month={month} />
      {session.user.admin && <Everyone month={month} />}
    </Page>
  );
}
