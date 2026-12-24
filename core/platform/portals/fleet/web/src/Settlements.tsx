/** Settling with riders: what they earned goes to Finance as a payout, and the cash they collected is handed in. */
import { act, Card, Empty, Form, formatMoney, FormMoney, FormSubmit, KeyValues, Loaded, Page, Picker, Rows, rules, send, useApi, useDesk, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import type { Board, Rider } from './api.ts';
import { num, text } from './common.tsx';

export const settleSchema = (cash: number) => {
  const say = `Use 0 to ${formatMoney(cash)}.`;
  return rules.money().required(say).max(cash, say);
};

function Settle({ rider, open, onDone }: Readonly<{ rider: Rider; open: PortalRecord[]; onDone: () => void }>) {
  const { api, boss } = useDesk('settlements');
  const earned = open.reduce((sum, e) => sum + num(e, 'amount'), 0);
  const form = useSchemaForm(y.object({ cashIn: settleSchema(rider.cash) }), {
    defaultValues: { cashIn: String(rider.cash) },
    onSubmit: async (v) => { if (await act(() => send('POST', api(`riders/${rider.id}/settle`), v), 'It is settled.')) onDone(); },
  });
  return (
    <Card title={rider.name}>
      <KeyValues items={[['Earned and not paid', formatMoney(earned)], ['Jobs', open.length], ['Cash held', formatMoney(rider.cash)]]} />
      {earned + rider.cash > 0 && (
        <Form form={form} label="Settle" sx={{ mt: 2 }}>
          <FormMoney name="cashIn" label="Cash handed in now" required hint="Finance pays what they earned; the cash is taken off what they hold." />
          <FormSubmit disabled={!boss}>Settle</FormSubmit>
        </Form>
      )}
    </Card>
  );
}

export function Settlements({ title }: Readonly<{ title: string }>) {
  const { api, go, query } = useDesk('settlements');
  const state = useApi<Board>(api('board'));
  const made = useRecords('settlements');
  const earnings = useRecords('earnings');
  const id = query.get('rider') ?? '';
  const open = earnings.items.filter((e) => e.values.rider === id && e.values.status === 'open');
  const again = () => { state.reload(); made.reload(); earnings.reload(); };
  return (
    <Page title={title} description="Only owners and admins settle.">
      <Loaded state={state}>
        {({ riders }) => {
          const rider = riders.find((r) => r.id === id);
          return (
            <>
              <Picker label="Rider" value={id} none="Choose a rider" options={riders.map((r) => ({ value: r.id, label: r.name }))} onChange={(r) => go(r && `?rider=${r}`)} />
              {rider ? <Settle key={`${rider.id}-${rider.cash}`} rider={rider} open={open} onDone={again} /> : <Empty>Choose a rider to settle with them.</Empty>}
            </>
          );
        }}
      </Loaded>
      <Card title="Settled">
        <Rows
          label="Settled" empty="Nothing settled yet." rows={made.items.filter((s) => !id || s.values.rider === id)} id={(s) => s.id}
          columns={[
            { label: 'Rider', cell: (s) => text(s, 'name') }, { label: 'Days', cell: (s) => `${text(s, 'from')} to ${text(s, 'until')}` }, { label: 'Jobs', cell: (s) => num(s, 'jobs'), end: true },
            { label: 'Earned', cell: (s) => formatMoney(num(s, 'earned')), end: true }, { label: 'Cash handed in', cell: (s) => formatMoney(num(s, 'cashIn')), end: true },
          ]}
        />
      </Card>
    </Page>
  );
}
