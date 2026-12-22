/** Staff at the counter: who they are, whether they have a PIN, and setting one. A PIN is shown to nobody afterwards. */
import {
  FormDialog, FormPassword, FormSelect, FormText, listQuery, moduleApi, notifySuccess, rules, StatusChip, useApi, usePortal, useSchemaForm, withQuery, y, type InferType, type RecordPage,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Line, Lines, Loaded, Page, send, useDesk } from './common.tsx';

export const pinSchema = y.object({ pin: y.string().trim().required('Enter a PIN.').matches(/^\d{4,8}$/, 'A PIN is 4 to 8 digits.') });

export const personSchema = y.object({
  name: rules.text(100).required('Enter the name.'),
  email: rules.text(200).email('Use an email address.'),
  role: y.string().required('Choose a role.'),
});

const ROLES = [{ value: 'cashier', label: 'Cashier' }, { value: 'manager', label: 'Manager' }];

function PersonDialog({ onClose, done }: Readonly<{ onClose: () => void; done: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(personSchema, {
    defaultValues: { name: '', email: '', role: 'cashier' },
    onSubmit: async (v: InferType<typeof personSchema>) => {
      await send('POST', moduleApi(org.slug, 'staff'), { values: { ...v, active: true } });
      notifySuccess('Added. Set a PIN for them next.');
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Add a person" submitLabel="Add" onClose={onClose}>
      <FormText name="name" label="Name" required />
      <FormText name="email" label="Email" hint="The sign-in email, so their bills carry their name" />
      <FormSelect name="role" label="Role" options={ROLES} required />
    </FormDialog>
  );
}

function PinDialog({ id, name, onClose, done }: Readonly<{ id: string; name: string; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(pinSchema, {
    defaultValues: { pin: '' },
    onSubmit: async (v: InferType<typeof pinSchema>) => {
      await send('POST', desk.url(`staff/${id}/pin`), v);
      notifySuccess('The PIN is set.');
      done();
      onClose();
    },
  });
  return <FormDialog form={form} title={`PIN of ${name}`} submitLabel="Set the PIN" onClose={onClose}><FormPassword name="pin" label="New PIN" required hint="4 to 8 digits. Keep it to yourself." /></FormDialog>;
}

export function Staff({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const [adding, setAdding] = useState(false);
  const [setting, setSetting] = useState<{ id: string; name: string } | null>(null);
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'staff'), listQuery({ filters: {}, pageSize: 200 })));
  return (
    <Page title={title} description={desk.boss ? 'Add people, then set their PIN. Managers approve big discounts, voids and refunds with theirs.' : 'Only owners and admins set PINs.'}>
      {desk.boss && <Button onClick={() => setAdding(true)}>Add a person</Button>}
      <Loaded state={list}>
        {(page) => (
          <Lines title="People at the counter" empty="Nobody yet. Add a cashier or a manager first.">
            {page.items.map((s) => (
              <Line
                key={s.id} main={String(s.values.name)} detail={`${String(s.values.role)}${s.values.active ? '' : ' · no longer working'}`}
                end={(
                  <>
                    <StatusChip label={s.values.pinSet ? 'Has a PIN' : 'No PIN'} tone={s.values.pinSet ? 'good' : 'warn'} />
                    <Button disabled={!desk.boss} onClick={() => setSetting({ id: s.id, name: String(s.values.name) })}>{s.values.pinSet ? 'Change PIN' : 'Set PIN'}</Button>
                  </>
                )}
              />
            ))}
          </Lines>
        )}
      </Loaded>
      {adding && <PersonDialog onClose={() => setAdding(false)} done={list.reload} />}
      {setting && <PinDialog id={setting.id} name={setting.name} onClose={() => setSetting(null)} done={list.reload} />}
    </Page>
  );
}
