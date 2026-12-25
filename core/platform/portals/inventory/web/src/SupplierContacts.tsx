/** Who of the suppliers may sign in: invite a person, send the invitation again, and take somebody off. */
import { act, Card, FormDialog, FormSelect, FormText, moment, Page, refTitle, Rows, rules, send, useConfirm, useDesk, useOptions, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Choice, text } from './common.tsx';

const SECTION = 'supplier-contacts';
const inviteSchema = y.object({ supplier: y.string().required('Choose the supplier.'), name: y.string().trim().required('Write their name.').max(100), email: rules.email().required('Write their email address.') });

function Invite({ onDone, onClose }: Readonly<{ onDone: () => void; onClose: () => void }>) {
  const { api } = useDesk(SECTION);
  const suppliers = useOptions('suppliers', 'name', { active: 'true' });
  const form = useSchemaForm(inviteSchema, {
    defaultValues: { supplier: '', name: '', email: '' },
    onSubmit: async ({ supplier, ...person }) => { await send('POST', api(`suppliers/${supplier}/contacts`), person); onDone(); },
  });
  return (
    <FormDialog title="Invite a supplier" description="They get an email with the address of their page. They sign in with a code, without a password." form={form} submitLabel="Invite" onClose={onClose}>
      <FormSelect name="supplier" label="Supplier" required options={suppliers} />
      <FormText name="name" label="Name of the person" required />
      <FormText name="email" label="Email" type="email" required />
    </FormDialog>
  );
}

export function Contacts({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk(SECTION);
  const { items, reload } = useRecords(SECTION);
  const confirm = useConfirm();
  const [invite, setInvite] = useState(false);
  const post = (c: PortalRecord, what: string, say: string) => act(() => send('POST', api(`contacts/${c.id}/${what}`)), say).then(reload);
  const remove = async (c: PortalRecord) => {
    if (await confirm({ title: `Remove ${text(c, 'name')}?`, message: 'They are signed out at once and cannot sign in again.', confirmLabel: 'Remove', destructive: true })) await post(c, 'remove', 'They are out.');
  };
  return (
    <Page title={title} description="These people see the purchase orders of their company, confirm them and send invoices." actions={<Button variant="contained" disabled={!boss} onClick={() => setInvite(true)}>Invite a supplier</Button>}>
      <Card title={title}>
        <Rows
          label={title} empty="Nobody is invited yet." rows={items} id={(c) => c.id}
          columns={[
            { label: 'Name', cell: (c) => text(c, 'name') }, { label: 'Email', cell: (c) => text(c, 'email') }, { label: 'Supplier', cell: (c) => refTitle(c, 'supplier') },
            { label: 'Status', cell: (c) => <Choice module={SECTION} value={c.values.status} /> }, { label: 'Last signed in', cell: (c) => (c.values.signedInAt ? moment(text(c, 'signedInAt')) : 'Never') },
            {
              label: 'Change', end: true, cell: (c) => c.values.status !== 'removed' && (
                <>
                  <Button size="small" color="inherit" disabled={!boss} aria-label={`Send again the invitation: ${text(c, 'name')}`} onClick={() => void post(c, 'invite', 'The invitation is on its way.')}>Send again</Button>
                  <Button size="small" color="error" disabled={!boss} aria-label={`Remove ${text(c, 'name')}`} onClick={() => void remove(c)}>Remove</Button>
                </>
              ),
            },
          ]}
        />
      </Card>
      {invite && <Invite onDone={() => { setInvite(false); reload(); }} onClose={() => setInvite(false)} />}
    </Page>
  );
}
