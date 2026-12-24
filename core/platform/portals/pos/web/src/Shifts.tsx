/** Shifts: who is at which register, and the closing of one with the cash counted. */
import {
  Card, Form, FormMoney, FormSelect, FormSubmit, FormText, notifySuccess, request, StatusChip, useApi, useSchemaForm, listQuery, moduleApi, usePortal, rules, withQuery, y,
  type InferType, type RecordPage,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import { useState } from 'react';
import type { Check, Shift } from './api.ts';
import { Line, Lines, Loaded, money, Page, send, useDesk, useOptions } from './common.tsx';

export const checksSchema = y.object({
  register: y.string().required('Choose the register.'),
  cash: rules.money().typeError('Enter a number').min(0, 'Use 0 or more').required('Count the cash in the drawer.'),
});

/** The checks before a shift opens: a paired device, the printer, the cash in the drawer and the settings. */
function OpeningChecks() {
  const desk = useDesk();
  const registers = useOptions('registers');
  const [found, setFound] = useState<{ checks: Check[]; summary: string } | null>(null);
  const form = useSchemaForm(checksSchema, {
    defaultValues: { register: '', cash: '' },
    onSubmit: async (v: InferType<typeof checksSchema>) => {
      setFound(await request(`${desk.url('shifts/checks')}?${new URLSearchParams({ register: v.register, cash: String(v.cash) }).toString()}`));
    },
  });
  return (
    <Card title="Before a shift opens">
      <Form form={form} label="Opening checks">
        <FormSelect name="register" label="Register" options={registers} required />
        <FormMoney name="cash" label="Cash in the drawer" required />
        <Box><FormSubmit>Run the checks</FormSubmit></Box>
      </Form>
      {found && (
        <Lines title={found.summary} empty="">
          {found.checks.map((c) => <Line key={c.id} main={c.label} detail={c.problem || undefined} end={<StatusChip label={c.ok ? 'OK' : 'Not OK'} tone={c.ok ? 'good' : 'bad'} />} />)}
        </Lines>
      )}
    </Card>
  );
}

export const closeSchema = y.object({
  closingCash: rules.money().typeError('Enter a number').required('Count the cash in the drawer.'),
  note: rules.text(300),
});

function Close({ shift, done }: Readonly<{ shift: Shift; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(closeSchema, {
    defaultValues: { closingCash: '', note: '' },
    onSubmit: async (v: InferType<typeof closeSchema>) => {
      const closed = await send<Shift>('POST', desk.url(`shifts/${shift.id}/close`), v);
      const gap = closed.values.variance;
      notifySuccess(gap === 0 ? 'Closed. The drawer is right.' : `Closed. The drawer is ${gap < 0 ? 'short' : 'over'} by ${money(Math.abs(gap))}.`);
      done();
    },
  });
  return (
    <Card title={`Close ${shift.values.title}`}>
      <Form form={form} label="Close the shift">
        <FormMoney name="closingCash" label="Cash counted in the drawer" required hint={`It should hold ${money(shift.expected)}`} />
        <FormText name="note" label="Note" />
        <Box><FormSubmit>Close the shift</FormSubmit></Box>
      </Form>
    </Card>
  );
}

export function Shifts({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const desk = useDesk();
  const list = useApi<RecordPage>(withQuery(moduleApi(org.slug, 'shifts'), listQuery({ filters: {}, pageSize: 25, sort: { field: 'openedAt', dir: 'desc' } })));
  const open = (list.data?.items ?? []).filter((s) => s.values.status === 'open');
  return (
    <Page title={title} description="A shift is opened at the counter with a PIN and the cash in the drawer. Close it with the cash counted.">
      <Loaded state={list}>
        {(page) => (
          <>
            <OpeningChecks />
            {open.map((s) => <OpenShift key={s.id} id={s.id} url={desk.url(`shifts/${s.id}`)} done={list.reload} />)}
            <Lines title="Shifts" empty="No shift has been opened yet.">
              {page.items.map((s) => (
                <Line
                  key={s.id} main={String(s.values.title)}
                  detail={`Opened with ${money(Number(s.values.openingCash))}${s.values.status === 'closed' ? ` · counted ${money(Number(s.values.closingCash))}, difference ${money(Number(s.values.variance))}` : ''}`}
                  end={<StatusChip label={String(s.values.status)} tone={s.values.status === 'open' ? 'good' : 'neutral'} />}
                />
              ))}
            </Lines>
          </>
        )}
      </Loaded>
    </Page>
  );
}

function OpenShift({ id, url, done }: Readonly<{ id: string; url: string; done: () => void }>) {
  const state = useApi<Shift>(url);
  return <Loaded state={state}>{(shift) => <Close key={id} shift={shift} done={done} />}</Loaded>;
}
