/** Paired devices: a tablet or phone at the counter gets a one-time code, and a manager can revoke it at any time. */
import {
  dateTimeText, FormDialog, FormSelect, FormText, listQuery, moduleApi, notifySuccess, rules, StatusChip, useApi, useChoices, usePortal, useSchemaForm, withQuery, y,
  type InferType, type RecordPage, type Tone,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import { useState } from 'react';
import { Line, Lines, Loaded, Page, send, useDesk, useOptions } from './common.tsx';

export const deviceSchema = y.object({
  name: rules.text(100).required('Name the device so you know it again.'),
  kind: y.string().required('Choose what the device does.'),
  register: y.string(),
  station: y.string(),
});

const TONE: Readonly<Record<string, Tone>> = { waiting: 'warn', paired: 'good', revoked: 'bad' };

function PairDialog({ onClose, onCode }: Readonly<{ onClose: () => void; onCode: (code: string) => void }>) {
  const desk = useDesk();
  const kinds = useChoices('devices', 'kind').options;
  const registers = useOptions('registers');
  const stations = useChoices('devices', 'station').options;
  const form = useSchemaForm(deviceSchema, {
    defaultValues: { name: '', kind: 'counter', register: '', station: '' },
    onSubmit: async (v: InferType<typeof deviceSchema>) => {
      const made = await send<{ code: string }>('POST', desk.url('devices'), v);
      onCode(made.code);
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Pair a device" submitLabel="Get the code" onClose={onClose}>
      <FormText name="name" label="Name" required />
      <FormSelect name="kind" label="It works as" options={kinds} required />
      <FormSelect name="register" label="Register" options={registers} hint="Leave empty to let it choose" />
      <FormSelect name="station" label="Kitchen station" options={stations} hint="For a kitchen display: it then shows only this station" />
    </FormDialog>
  );
}

export function Devices({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const [pairing, setPairing] = useState(false);
  const [code, setCode] = useState('');
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'devices'), listQuery({ filters: {}, pageSize: 100 })));
  const revoke = async (id: string) => {
    await send('POST', desk.url(`devices/${id}/revoke`));
    notifySuccess('The device is revoked.');
    list.reload();
  };
  return (
    <Page title={title} description="Tablets and phones that sell at the counter. A code works once, for 15 minutes. A kitchen display opens /kitchen on this site and types the code there.">
      {desk.boss && <Button onClick={() => setPairing(true)}>Pair a device</Button>}
      {code && <Alert severity="success" onClose={() => setCode('')}>Type this code on the device: <strong>{code}</strong>. It is shown only now.</Alert>}
      <Loaded state={list}>
        {(page) => (
          <Lines title="Devices" empty="No device is paired yet.">
            {page.items.map((d) => (
              <Line
                key={d.id} main={String(d.values.name)}
                detail={d.values.seenAt ? `Last seen ${dateTimeText(new Date(String(d.values.seenAt)))}` : 'Never seen'}
                end={(
                  <>
                    <StatusChip label={String(d.values.status)} tone={TONE[String(d.values.status)]} />
                    {desk.boss && d.values.status !== 'revoked' && <Button onClick={() => void revoke(d.id)}>Revoke</Button>}
                  </>
                )}
              />
            ))}
          </Lines>
        )}
      </Loaded>
      {pairing && <PairDialog onClose={() => setPairing(false)} onCode={setCode} />}
    </Page>
  );
}
