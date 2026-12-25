/** The lists of the IT register: devices, licences and applications with who has them, and what people ask for with its steps. */
import {
  act, Card, DetailDrawer, formatDate, formatDateTime, KeyValues, Line, Lines, Loaded, ModuleDataTable, Page, PanelSection, type PortalRecord, recordApi, request, StatusChip, useApi, useConfirm,
  useParam, usePortal,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { type ReactNode, useRef, useState } from 'react';
import { type Holding, type ItemPage, facts, itPath, stepsOf, useModule, WORDS } from './it.ts';
import { BackForm, GiveForm, type Moving, RecordForm, StepForm } from './ItForms.tsx';

const at = (v: unknown) => formatDateTime(String(v));

/** One time somebody had something: since when, until when, and a button while they still have it. */
export function HoldingLine({ holding: h, by, onBack }: Readonly<{ holding: Holding; by: 'person' | 'title'; onBack?: () => void }>) {
  const v = h.values;
  const over = Boolean(v.endedAt);
  const detail = [`Since ${at(v.since)}`, v.role, v.endsOn && `until ${formatDate(String(v.endsOn))}`, over && `back ${at(v.endedAt)}`, v.note, v.endNote].filter(Boolean).join(' · ');
  return <Line main={String(v[by])} detail={detail} end={over ? <StatusChip label="Given back" /> : onBack && <Button color="inherit" size="small" onClick={onBack}>Take back</Button>} />;
}

/** Deletes a record after asking. */
function useDelete(module: string, gone: () => void) {
  const { org } = usePortal();
  const confirm = useConfirm();
  return async (r: PortalRecord) => {
    if (!(await confirm({ title: 'Delete it?', message: 'It leaves this list. You find it again under Deleted.', confirmLabel: 'Delete', destructive: true }))) return;
    if (await act(() => request(`${recordApi(org.slug, module, r.id)}?version=${r.version}`, { method: 'DELETE' }), 'Deleted.')) gone();
  };
}

function Item({ module, id, changed, gone }: Readonly<{ module: string; id: string; changed: () => void; gone: () => void }>) {
  const { org } = usePortal();
  const state = useApi<ItemPage>(itPath(org.slug, `items/${module}/${id}`));
  const [form, setForm] = useState<'edit' | 'give' | Holding | null>(null);
  const { fields } = useModule(module);
  const remove = useDelete(module, gone);
  const close = () => setForm(null);
  const done = () => { close(); state.reload(); changed(); };
  return (
    <Loaded state={state}>
      {({ record, holdings, canManage }) => {
        // Access is given and taken by whoever runs the organization, and a device goes to one person at a time.
        const may = module !== 'it-apps' || canManage;
        const free = module !== 'it-assets' || record.values.status === 'in-stock';
        return (
          <>
            <PanelSection title="Details">
              <KeyValues items={facts(fields, record)} />
              <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mt: 2 }}>
                {may && free && <Button variant="contained" color="inherit" onClick={() => setForm('give')}>{WORDS[module]!.give}</Button>}
                <Button variant="outlined" color="inherit" onClick={() => setForm('edit')}>Edit</Button>
                <Button color="error" onClick={() => void remove(record)}>Delete</Button>
              </Stack>
            </PanelSection>
            <Lines title="Who has it, and who had it" empty={WORDS[module]!.none}>
              {holdings.map((h) => <HoldingLine key={h.id} holding={h} by="person" onBack={may ? () => setForm(h) : undefined} />)}
            </Lines>
            {form === 'edit' && <RecordForm module={module} record={record} onDone={done} onClose={close} />}
            {form === 'give' && <GiveForm module={module} item={record} onDone={done} onClose={close} />}
            {form !== null && typeof form === 'object' && <BackForm holding={form} onDone={done} onClose={close} />}
          </>
        );
      }}
    </Loaded>
  );
}

function Request({ module, id, changed, gone }: Readonly<{ module: string; id: string; changed: () => void; gone: () => void }>) {
  const { org, session } = usePortal();
  const state = useApi<PortalRecord>(recordApi(org.slug, module, id));
  const [form, setForm] = useState<'edit' | Moving | null>(null);
  const { fields } = useModule(module);
  const remove = useDelete(module, gone);
  const boss = session.user.admin || ['owner', 'admin'].includes(org.role);
  const close = () => setForm(null);
  const done = () => { close(); state.reload(); changed(); };
  return (
    <Loaded state={state}>
      {(r) => {
        const v = r.values;
        const steps = stepsOf(module, String(v.status), boss, v.requestedBy === session.user.email);
        return (
          <PanelSection title={String(v.title)}>
            <KeyValues items={facts(fields.filter((f) => f.key !== 'title'), r)} />
            <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mt: 2 }}>
              {steps.map((s, i) => (
                <Button key={s.to} variant={i === 0 && !s.asker ? 'contained' : 'outlined'} color="inherit" onClick={() => setForm({ module, id, version: r.version, title: String(v.title), ...s })}>{s.label}</Button>
              ))}
              {v.status === 'requested' && <Button color="inherit" onClick={() => setForm('edit')}>Edit</Button>}
              {['requested', 'rejected', 'withdrawn'].includes(String(v.status)) && <Button color="error" onClick={() => void remove(r)}>Delete</Button>}
            </Stack>
            {form === 'edit' && <RecordForm module={module} record={r} onDone={done} onClose={close} />}
            {form !== null && form !== 'edit' && <StepForm step={form} onDone={done} onClose={close} />}
          </PanelSection>
        );
      }}
    </Loaded>
  );
}

/** A request in a drawer, from its own list or from the desk. */
export function RequestDrawer({ open, changed, onClose }: Readonly<{ open: { module: string; id: string } | null; changed: () => void; onClose: () => void }>) {
  return (
    <DetailDrawer open={open !== null} onClose={onClose} title="Request" width="md">
      {open && <Request key={open.id} module={open.module} id={open.id} changed={changed} gone={() => { changed(); onClose(); }} />}
    </DetailDrawer>
  );
}

function List({ module: id, title, description, add, empty, children }: Readonly<{
  module: string; title: string; description: string; add: string; empty: string; children: (id: string | null, reload: () => void, close: () => void) => ReactNode;
}>) {
  const module = useModule(id);
  const [opened, setOpened] = useParam('record');
  const [adding, setAdding] = useState(false);
  const refetch = useRef<(() => void) | null>(null);
  const reload = () => refetch.current!();
  return (
    <Page title={title} description={description} actions={<Button variant="contained" color="inherit" onClick={() => setAdding(true)}>{add}</Button>}>
      <Card><ModuleDataTable module={module} tableId={`tech-${id}`} onRowClick={(r) => setOpened(r.id)} refetchRef={refetch} emptyText={empty} /></Card>
      {adding && <RecordForm module={id} onDone={() => { setAdding(false); reload(); }} onClose={() => setAdding(false)} />}
      {children(opened, reload, () => setOpened(null))}
    </Page>
  );
}

const itemPage = (id: string, add: string, empty: string) => function ItemsPage({ title }: Readonly<{ title: string }>) {
  const { singular } = useModule(id);
  return (
    <List module={id} title={title} description={WORDS[id]!.what} add={add} empty={empty}>
      {(opened, reload, close) => (
        <DetailDrawer open={opened !== null} onClose={close} title={singular} width="md">
          {opened && <Item key={opened} module={id} id={opened} changed={reload} gone={() => { reload(); close(); }} />}
        </DetailDrawer>
      )}
    </List>
  );
};

const requestPage = (id: string, description: string, add: string, empty: string) => function RequestsPage({ title }: Readonly<{ title: string }>) {
  return (
    <List module={id} title={title} description={description} add={add} empty={empty}>
      {(opened, reload, close) => <RequestDrawer open={opened === null ? null : { module: id, id: opened }} changed={reload} onClose={close} />}
    </List>
  );
};

export const Devices = itemPage('it-assets', 'Add a device', 'No devices yet. Add the first laptop or phone.');
export const Licences = itemPage('it-licences', 'Add a licence', 'No licences yet. Add the software you pay for.');
export const Applications = itemPage('it-apps', 'Add an application', 'No applications yet. Add the tools people ask access to.');
export const AccessRequests = requestPage('it-access', 'Ask for access to a tool, another role, a new password or the end of access. An owner or admin decides.', 'Ask for access', 'Nobody asked for access yet.');
export const PurchaseRequests = requestPage('it-purchases', 'Ask for hardware or software. An owner or admin decides, orders it and you say when it is here.', 'Ask to buy something', 'Nobody asked to buy anything yet.');
export const ChangeRequests = requestPage('it-changes', 'Planned changes to systems, with the way back. A standard change is agreed in advance; the others need a decision.', 'Plan a change', 'No changes planned yet.');
