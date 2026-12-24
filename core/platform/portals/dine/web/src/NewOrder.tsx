/** The team takes an order: at a table, to take away, or to deliver. It goes to the kitchen at once. */
import {
  Card, Form, FormPhone, FormRadio, FormSelect, FormSubmit, FormText, Loaded, Page, rules, send, Side, useApi, useDesk, useOptions, useSchemaForm, withQuery, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { GuestMenu, OrderPage } from './api.ts';
import { Chosen, lines, MenuList, type Picked } from './Basket.tsx';

const KINDS = [{ value: 'dine-in', label: 'At a table' }, { value: 'takeaway', label: 'Takeaway' }, { value: 'delivery', label: 'Delivery' }];

export const orderSchema = y.object({
  kind: y.string().required(), branch: y.string().required('Choose the restaurant.'),
  table: y.string().default('').when('kind', { is: 'dine-in', then: (s) => s.required('Choose the table.') }),
  guestName: rules.text(100),
  guestPhone: rules.phone().when('kind', { is: 'delivery', then: (s) => s.required('The rider needs a phone number.') }),
  address: rules.text(500).when('kind', { is: 'delivery', then: (s) => s.required('Write where it goes.') }),
  note: rules.text(500),
});

/** The menu of a restaurant for one kind of order. */
export const useMenu = (org: string, branch: string, kind: string) => useApi<GuestMenu>(branch ? withQuery(`/api/public/dine/${org}/menu/${branch}`, `kind=${kind}`) : null);

export function NewOrder({ first }: Readonly<{ first: string }>) {
  const { api, go, org, query } = useDesk('orders');
  const [picked, setPicked] = useState<Picked[]>([]);
  const branches = useOptions('branches', 'name', { active: 'true' });
  const form = useSchemaForm(orderSchema, {
    defaultValues: { kind: 'dine-in', branch: first, table: query.get('table') ?? '', guestName: '', guestPhone: '', address: '', note: '' },
    onSubmit: async (v) => {
      const { table, address, ...rest } = v;
      const made = await send<OrderPage>('POST', api('orders'), { ...rest, ...(v.kind === 'dine-in' && { table }), ...(v.kind === 'delivery' && { address }), lines: lines(picked) });
      go(`/${made.order.id}`);
    },
  });
  const [kind, branch] = form.watch(['kind', 'branch']) as [string, string];
  const tables = useOptions('tables', 'name', { active: 'true', branch: branch || '-' });
  const menu = useMenu(org, branch, kind);
  // Another restaurant or kind has another menu.
  const again = () => { setPicked([]); form.setValue('table', ''); };
  return (
    <Page title="New order" actions={<Button color="inherit" onClick={() => go('')}>All orders</Button>}>
      <Side>
        <Stack spacing={2}>
          {branch ? <Loaded state={menu}>{(m) => <MenuList categories={m.categories} org={org} onAdd={(p) => setPicked([...picked, p])} />}</Loaded> : <Typography color="text.secondary">Choose the restaurant to see its menu.</Typography>}
        </Stack>
        <Card title="The order">
          <Form form={form} label="The order">
            <FormRadio name="kind" label="Kind" row options={KINDS} onChange={again} />
            <FormSelect name="branch" label="Restaurant" required options={branches} onChange={again} />
            {kind === 'dine-in' && <FormSelect name="table" label="Table" required options={tables} />}
            <FormText name="guestName" label="Guest" />
            <FormPhone name="guestPhone" label="Phone" required={kind === 'delivery'} />
            {kind === 'delivery' && <FormText name="address" label="Deliver to" required multiline minRows={2} />}
            <FormText name="note" label="Note for the kitchen" />
            {picked.length > 0 && <Chosen picked={picked} onChange={setPicked} />}
            <Box><FormSubmit busyLabel="Sending…" disabled={picked.length === 0}>Send to the kitchen</FormSubmit></Box>
          </Form>
        </Card>
      </Side>
    </Page>
  );
}
