/**
 * The ledger: what the business spent, its bill, who paid it, how much of it they have been paid back (the status
 * follows from the amounts; only a rejection is chosen) and refunds received against it. The totals follow the search
 * and the filters. Categories, payment methods and the rest come from the expense settings.
 */
import {
  DataTable, DetailDrawer, errorMessage, fileUrl, formatDate, formatMoney, KeyValues, notifyError, notifySuccess, PanelSection, request, SectionHeader, Stat, useApi, useConfirm, usePortal,
  type DataColumn, type FetchRows, type PortalRecord, type TableQuery,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useMemo, useRef, useState } from 'react';
import { deleteLedger, jsonList, ledgerNamesPath, ledgerPath, num, optionsPath, str, type LedgerNames, type LedgerPage, type LedgerRefund, type Options } from './api.ts';
import { Empty, Status, useManager, WriteButton } from './common.tsx';
import { billOf, LedgerDialog, RefundsDialog } from './LedgerDialogs.tsx';
import { labelOf, LedgerFilters, NO_FILTER } from './LedgerFilters.tsx';
import { LinkedRecord } from './Related.tsx';

/** A page of the ledger as the server takes it. */
export const pageWords = (q: TableQuery) => ({ q: q.search, sort: q.sort?.field ?? '', dir: q.sort?.dir ?? '', page: String(q.page), pageSize: String(q.pageSize) });
/** How far an expense is: a supplier's bill is to pay or paid, any other is paid back or not. */
const stateOf = (r: PortalRecord) => r.values.billStatus || r.values.compensationStatus;
const net = (r: PortalRecord) => num(r.values.netAmount) ?? num(r.values.amount);

export function Ledger({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const options = useApi<Options>(optionsPath(org.slug));
  const names = useApi<LedgerNames>(ledgerNamesPath(org.slug));
  const [filter, setFilter] = useState(NO_FILTER);
  const [sums, setSums] = useState<LedgerPage['sums'] | null>(null);
  const [open, setOpen] = useState<PortalRecord | null>(null);
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [refunds, setRefunds] = useState(false);
  const refetch = useRef<(() => void) | null>(null);
  const fetchRows = useCallback<FetchRows<PortalRecord>>(async (query, signal) => {
    const page = await request<LedgerPage>(ledgerPath(org.slug, { ...filter, ...pageWords(query) }), { signal });
    setSums(page.sums);
    return { rows: page.items, total: page.total };
  }, [org.slug, filter]);
  const reload = () => {
    refetch.current!();
    names.reload();
  };
  const columns = useMemo<DataColumn<PortalRecord>[]>(() => {
    const column = (field: string, header: string, more: Partial<DataColumn<PortalRecord>> = {}): DataColumn<PortalRecord> => ({ field, header, filterable: false, value: (r) => r.values[field], ...more });
    const named = (field: string, header: string, kind: string, more = {}) => column(field, header, { value: (r) => labelOf(options.data, kind, str(r.values[field])), ...more });
    return [
      column('date', 'Date', { type: 'date' }),
      column('description', 'Description', { hideable: false }),
      named('category', 'Category', 'category'),
      column('vendor', 'Vendor', { hidden: true }),
      named('paymentMethod', 'Paid with', 'payment-method', { sortable: false, hidden: true }),
      column('relatedTo', 'Spent on', { sortable: false, value: (r) => [labelOf(options.data, 'related-type', str(r.values.relatedType)), str(r.values.relatedTo)].filter(Boolean).join(': ') }),
      column('paidBy', 'Paid by', { sortable: false }),
      column('amount', 'Amount', { type: 'number', render: (r) => formatMoney(num(r.values.amount)) }),
      column('netAmount', 'Net', { type: 'number', value: net, render: (r) => formatMoney(net(r)) }),
      named('costCentre', 'Cost centre', 'cost-centre', { sortable: false, hidden: true }),
      column('compensationStatus', 'Paid back', { sortable: false, render: (r) => <Status value={stateOf(r)} /> }),
      column('attachment', 'Bill', { sortable: false, value: (r) => (billOf(r).length ? 'Yes' : 'Missing') }),
    ];
  }, [options.data]);

  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Company spend, who paid it and what is still owed back." actions={<WriteButton variant="contained" size="medium" onClick={() => setEditing('new')}>New expense</WriteButton>} />
      <LedgerFilters value={filter} onChange={setFilter} options={options.data} names={names.data} />
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        <Stat label="Spent" value={formatMoney(sums?.amount ?? 0)} />
        <Stat label="Refunds received" value={formatMoney(sums?.refunded ?? 0)} />
        <Stat label="Net spend" value={formatMoney(sums?.net ?? 0)} />
        <Stat label="Still owed back" value={formatMoney(sums?.pending ?? 0)} />
      </Box>
      <DataTable
        tableId="finance.ledger" ariaLabel="Ledger" columns={columns} fetchRows={fetchRows} getRowId={(r) => r.id} rowLabel={(r) => str(r.values.description)}
        onRowClick={setOpen} refetchRef={refetch} defaultSort={{ field: 'date', dir: 'desc' }} searchPlaceholder="Search the ledger" emptyText="No expense matches."
      />
      {open && (
        <LedgerDrawer
          entry={open} options={options.data} onClose={() => setOpen(null)} onEdit={() => setEditing(open)} onRefunds={() => setRefunds(true)}
          onDeleted={() => { setOpen(null); reload(); }}
        />
      )}
      {editing && (
        <LedgerDialog
          entry={editing === 'new' ? null : editing} options={options.data} names={names.data} onClose={() => setEditing(null)}
          onDone={(saved) => { setEditing(null); if (open) setOpen(saved); reload(); }}
        />
      )}
      {open && refunds && <RefundsDialog entry={open} onClose={() => setRefunds(false)} onChanged={(next) => { setOpen(next); reload(); }} />}
    </Stack>
  );
}

function LedgerDrawer({ entry, options, onClose, onEdit, onRefunds, onDeleted }: Readonly<{ entry: PortalRecord; options: Options | null; onClose: () => void; onEdit: () => void; onRefunds: () => void; onDeleted: () => void }>) {
  const { org, session } = usePortal();
  const manager = useManager();
  const confirm = useConfirm();
  const v = entry.values;
  const list = jsonList<LedgerRefund>(v.refunds);
  const name = (kind: string, key: string) => labelOf(options, kind, str(v[key]));
  const mine = entry.createdBy.toLowerCase() === session.user.email.toLowerCase() && !num(v.compensatedAmount);
  const remove = async () => {
    if (!(await confirm({ title: `Delete “${str(v.description)}”?`, message: 'It leaves the ledger and every total.', confirmLabel: 'Delete', destructive: true }))) return;
    try {
      await deleteLedger(org.slug, entry);
      notifySuccess('The expense was deleted.');
      onDeleted();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <DetailDrawer
      open onClose={onClose} title={str(v.description)} subtitle={formatDate(str(v.date))} actions={<Status value={stateOf(entry)} />}
      footer={(
        <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap' }}>
          <WriteButton variant="contained" onClick={onEdit}>Edit</WriteButton>
          <WriteButton onClick={onRefunds}>Refunds</WriteButton>
          {(manager || mine) && <WriteButton color="error" onClick={() => void remove()}>Delete</WriteButton>}
        </Stack>
      )}
    >
      <KeyValues items={[
        ['Amount', formatMoney(num(v.amount))], ['Net of refunds', formatMoney(net(entry))], ['Category', name('category', 'category')], ['Paid with', name('payment-method', 'paymentMethod')],
        ['Vendor', str(v.vendor)], ['Bill or reference', str(v.reference)], ['Spent on a', name('related-type', 'relatedType')], ['Which one', str(v.relatedTo)],
        ['Cost centre', name('cost-centre', 'costCentre')], ['Pay the supplier by', str(v.dueDate) && `${formatDate(str(v.dueDate))}${str(v.billPaidOn) ? `, paid on ${formatDate(str(v.billPaidOn))}` : ''}`],
        ['Added by', entry.createdBy],
      ]} />
      {str(v.relatedRecord) && <LinkedRecord type={str(v.relatedType)} record={str(v.relatedRecord)} />}
      <PanelSection title="Bill">
        {billOf(entry).length === 0 ? <Empty>No bill attached. Edit the expense to add it.</Empty> : billOf(entry).map((f) => <Link key={f.id} href={fileUrl(org.slug, f.id)} target="_blank" rel="noreferrer">{f.name}</Link>)}
      </PanelSection>
      <PanelSection title="Paying them back">
        <KeyValues items={[
          ['Paid by', str(v.paidBy)], ['Paid back', formatMoney(num(v.compensatedAmount) ?? 0)], ['Still owed', formatMoney(num(v.pendingCompensation) ?? 0)],
          ['How', name('compensation-method', 'compensationMethod')], ['Paid back on', str(v.compensationDate) && formatDate(str(v.compensationDate))], ['Reference', str(v.compensationReference)],
        ]} />
      </PanelSection>
      <PanelSection title="Refunds received">
        {list.length === 0 ? <Empty>No refund received yet.</Empty> : list.map((r) => <Typography key={r.id} variant="body2">{[`${formatMoney(r.amount)} on ${formatDate(r.date)}`, r.note].filter(Boolean).join(': ')}</Typography>)}
      </PanelSection>
    </DetailDrawer>
  );
}
