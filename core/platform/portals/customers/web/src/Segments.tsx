/** Segments: groups of customers by what they do, who is in one now, and a message to them. */
import { Card, Form, formatMoney, FormSubmit, FormText, Loaded, moment, notifySuccess, Page, Picker, Rows, send, UrlTabs, useApi, useConfirm, useDesk, useOptions, useSchemaForm, y } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import type { SegmentPage, Sent } from './api.ts';
import { Everything, text } from './common.tsx';

export const offerSchema = y.object({
  subject: y.string().trim().max(150, 'Use up to 150 letters.').required('Write a subject.'), text: y.string().trim().max(1000, 'Use up to 1000 letters.').required('Write the message.'),
});

function Offer({ id, total }: Readonly<{ id: string; total: number }>) {
  const { api } = useDesk('segments');
  const confirm = useConfirm();
  const form = useSchemaForm(offerSchema, {
    defaultValues: { subject: '', text: '' },
    onSubmit: async (v) => {
      if (!await confirm({ title: 'Send this message?', message: `It goes to the customers of this segment who get offers (${total} at most) and cannot be taken back.`, confirmLabel: 'Send' })) return;
      const { sent, skipped } = await send<Sent>('POST', api(`segments/${id}/message`), v);
      notifySuccess(skipped ? `Sent to ${sent}. ${skipped} get no offers or cannot be reached.` : `Sent to ${sent}.`);
      form.reset();
    },
  });
  return (
    <Card title="Message them">
      <Form form={form} label="Message">
        <FormText name="subject" label="Subject" required />
        <FormText name="text" label="Message" required multiline minRows={3} />
        <FormSubmit busyLabel="Sending…">Send</FormSubmit>
      </Form>
    </Card>
  );
}

function One({ id }: Readonly<{ id: string }>) {
  const { api, boss, open } = useDesk('segments');
  const state = useApi<SegmentPage>(api(`segments/${id}`));
  return (
    <Loaded state={state}>
      {({ segment, items, total }) => (
        <Stack spacing={2}>
          <Card title={`${String(segment.values.name)}: ${total}`}>
            <Rows
              label="Customers in this segment" empty="Nobody fits these rules now." rows={items} id={(c) => c.id} onOpen={(c) => open('customers', `?customer=${c.id}`)}
              columns={[
                { label: 'Name', cell: (c) => String(c.values.name) }, { label: 'Phone', cell: (c) => text(c.values.phone) }, { label: 'Last seen', cell: (c) => (c.values.lastSeen ? moment(String(c.values.lastSeen)) : '—') },
                { label: 'Visits', cell: (c) => text(c.values.visits), end: true }, { label: 'Spent', cell: (c) => formatMoney(Number(c.values.spent)), end: true },
              ]}
            />
          </Card>
          {boss && total > 0 && <Offer id={id} total={total} />}
        </Stack>
      )}
    </Loaded>
  );
}

function Look() {
  const { query, go } = useDesk('segments');
  const options = useOptions('segments');
  const shown = query.get('segment') ?? '';
  return (
    <Stack spacing={2}>
      <Picker label="Segment" value={options.some((o) => o.value === shown) ? shown : ''} options={options} none="Choose a segment" onChange={(v) => go(v && `?segment=${v}`)} />
      {shown && <One key={shown} id={shown} />}
    </Stack>
  );
}

export function Segments({ title }: Readonly<{ title: string }>) {
  return (
    <Page title={title} description="Customers who fit every rule you fill in. Who is in a segment is counted again every hour.">
      <UrlTabs label="Segments" items={[{ value: 'who', label: 'Who is in it', content: <Look /> }, { value: 'rules', label: 'Segments and their rules', content: <Everything module="segments" title="All segments" /> }]} />
    </Page>
  );
}
