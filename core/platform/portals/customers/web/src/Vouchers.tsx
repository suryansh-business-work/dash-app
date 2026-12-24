/** Vouchers: take one by its code, see every one, and (owners) call one off. */
import { act, Card, Form, FormSubmit, FormText, Page, refTitle, Rows, send, useConfirm, useDesk, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { Choice } from './common.tsx';

export const codeSchema = y.object({ code: y.string().trim().uppercase().required('Enter the code of the voucher.') });

export function Vouchers({ title }: Readonly<{ title: string }>) {
  const { api, boss } = useDesk('vouchers');
  const confirm = useConfirm();
  const { items, reload } = useRecords('vouchers');
  const settle = async (code: string, status: 'used' | 'cancelled', done: string): Promise<boolean> => {
    const worked = await act(() => send('POST', api(`vouchers/${encodeURIComponent(code)}`), { status }), done);
    if (worked) reload();
    return worked;
  };
  const form = useSchemaForm(codeSchema, { defaultValues: { code: '' }, onSubmit: async ({ code }) => { if (await settle(code, 'used', 'Voucher taken.')) form.reset(); } });
  const cancel = async (v: PortalRecord) => {
    const sure = await confirm({ title: 'Cancel this voucher?', message: `The customer gets ${String(v.values.points)} points back.`, confirmLabel: 'Cancel it', destructive: true });
    if (sure) await settle(String(v.values.code), 'cancelled', 'Cancelled, and the points are back.');
  };
  return (
    <Page title={title} description="A customer shows the code of a voucher they got for points.">
      <Card title="Take a voucher">
        <Form form={form} label="Take a voucher"><FormText name="code" label="Code" required /><FormSubmit busyLabel="Checking…">Take it</FormSubmit></Form>
      </Card>
      <Card title="All vouchers">
        <Rows
          label="All vouchers" empty="No vouchers yet." rows={items} id={(v) => v.id}
          columns={[
            { label: 'Code', cell: (v) => String(v.values.code) }, { label: 'Customer', cell: (v) => refTitle(v, 'customer') }, { label: 'Reward', cell: (v) => String(v.values.what) },
            { label: 'Until', cell: (v) => String(v.values.until) }, { label: 'Status', cell: (v) => <Choice module="vouchers" value={v.values.status} /> },
            { label: '', end: true, cell: (v) => (boss && v.values.status === 'ready' ? <Button size="small" color="error" onClick={() => void cancel(v)}>Cancel</Button> : null) },
          ]}
        />
      </Card>
    </Page>
  );
}
