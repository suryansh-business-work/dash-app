/** Clients: everyone, and one with what they like, what to be careful about, their visits, packages and memberships. */
import { Card, Form, formatMoney, FormRecordInput, KeyValues, Loaded, ModuleSection, moment, Page, refTitle, Rows, Side, UrlTabs, useApi, useDesk, usePortal, useSchemaForm, useWatch, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Stack from '@mui/material/Stack';
import { useEffect } from 'react';
import type { ClientPage } from './api.ts';
import { CLIENT } from './BookForm.tsx';
import { Choice } from './common.tsx';

const text = (v: unknown): string => String(v ?? '') || '—';

function History({ id }: Readonly<{ id: string }>) {
  const { api, open } = useDesk('clients');
  const state = useApi<ClientPage>(api(`clients/${id}`));
  return (
    <Loaded state={state}>
      {({ client: { values: c }, appointments, packages, memberships }) => (
        <Stack spacing={2}>
          {c.allergies ? <Alert severity="warning">Careful: {String(c.allergies)}</Alert> : null}
          <Side>
            <Card title={String(c.name)}>
              <KeyValues items={[
                ['Phone', text(c.phone)], ['Email', text(c.email)], ['Birthday', text(c.birthday)], ['Likes', text(c.preferences)], ['Visits', text(c.visits ?? 0)], ['Last visit', text(c.lastVisit)],
                ...(c.spent == null ? [] : [['Spent', formatMoney(Number(c.spent))] as [string, string]]),
              ]} />
            </Card>
            <Card title="Packages and memberships">
              <Rows
                label="Plans" empty="No packages or memberships." rows={[...packages, ...memberships]} id={(p) => p.id}
                columns={[
                  { label: 'What', cell: (p) => refTitle(p, 'package') || refTitle(p, 'membership') || String(p.values.label) }, { label: 'Until', cell: (p) => String(p.values.until) },
                  { label: 'Left', cell: (p) => (p.values.sessions ? `${String(p.values.left)} of ${String(p.values.sessions)}` : `${String(p.values.discountPercent)} % off`) },
                  { label: 'Status', cell: (p) => <Choice module="client-packages" value={p.values.status} /> },
                ]}
              />
            </Card>
          </Side>
          <Card title="Visits">
            <Rows
              label="Visits" empty="No visits yet." rows={appointments} id={(a) => a.id} onOpen={(a) => open('appointments', `/${a.id}`)}
              columns={[
                { label: 'When', cell: (a) => moment(a.values.startsAt) }, { label: 'Services', cell: (a) => a.values.what }, { label: 'Status', cell: (a) => <Choice value={a.values.status} /> },
                { label: 'Total', cell: (a) => formatMoney(a.values.total), end: true },
              ]}
            />
          </Card>
        </Stack>
      )}
    </Loaded>
  );
}

function Find() {
  const { query, go } = useDesk('clients');
  const shown = query.get('client') ?? '';
  const form = useSchemaForm(y.object({ client: y.string().default('') }), { defaultValues: { client: shown } });
  const client = String(useWatch({ control: form.control, name: 'client' }));
  useEffect(() => { if (client !== shown) go(client && `?client=${client}`); }, [client]);
  return (
    <Stack spacing={2}>
      <Form form={form} label="Find a client"><FormRecordInput field={{ ...CLIENT, required: false }} /></Form>
      {shown && <History key={shown} id={shown} />}
    </Stack>
  );
}

export function Clients({ title }: Readonly<{ title: string }>) {
  const module = usePortal().definition.modules.find((m) => m.id === 'clients')!;
  return (
    <Page title={title}>
      <UrlTabs label="Clients" items={[{ value: 'history', label: 'History', content: <Find /> }, { value: 'list', label: 'All clients', content: <ModuleSection module={module} title="All clients" /> }]} />
    </Page>
  );
}
