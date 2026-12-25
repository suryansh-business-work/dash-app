/**
 * Expense claims: money I spent for work, for Finance to approve and pay. A claim can be changed or withdrawn until
 * Finance has decided it. A receipt is not required: Finance chases a missing one before deciding.
 */
import {
  Card, dates, formatDate, formatMoney, FormDate, FormDialog, FormMoney, FormSelect, FormText, moduleApi, recordApi, request, SectionHeader, Stat, UrlTabs, useApi, useChoices, usePortal, useSchemaForm,
  ScrollBox, type FileValue, type PortalRecord, t,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { minePath, num, str, withdrawClaim, type Mine } from './api.ts';
import { Empty, Loading, Problem, Status, More } from './common.tsx';
import { FormUpload } from './FormUpload.tsx';
import { expenseSchema } from './schemas.ts';

export const canEdit = (claim: PortalRecord): boolean => claim.values.status === 'submitted';

const TABS = [
  { value: 'all', label: 'All' },
  { value: 'submitted', label: 'Waiting' },
  { value: 'approved', label: 'Approved' },
  { value: 'paid', label: 'Paid' },
  { value: 'rejected', label: 'Rejected' },
  { value: 'withdrawn', label: 'Withdrawn' },
];

/** Claims of one status that hold every word of the search in what they say. */
export function matching(claims: PortalRecord[], status: string, search: string): PortalRecord[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  return claims.filter((c) => {
    if (status !== 'all' && c.values.status !== status) return false;
    const text = ['description', 'claimNumber', 'merchant', 'billNumber', 'notes'].map((k) => str(c.values[k])).join(' ').toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

export function Expenses({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const mine = useApi<Mine>(minePath(org.slug, 'expense-claims'));
  const [search, setSearch] = useState('');
  const [editing, setEditing] = useState<PortalRecord | 'new' | null>(null);
  const [withdrawing, setWithdrawing] = useState<PortalRecord | null>(null);

  if (mine.loading && !mine.data) return <Loading />;
  if (mine.error && !mine.data) return <Problem error={mine.error} retry={mine.reload} />;
  const items = mine.data!.items;
  const sum = (status: string) => matching(items, status, '').reduce((t, c) => t + (num(c.values.amount) ?? 0), 0);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Claim back money spent for work; Finance approves and pays it."
        actions={<Button variant="contained" color="inherit" onClick={() => setEditing('new')}>New claim</Button>}
      />
      <Box sx={{ display: 'grid', gap: 1.5, gridTemplateColumns: { xs: '1fr', sm: 'repeat(3, 1fr)' } }}>
        <Stat label="Waiting for Finance" value={formatMoney(sum('submitted'))} />
        <Stat label="Approved, not paid" value={formatMoney(sum('approved'))} />
        <Stat label="Paid" value={formatMoney(sum('paid'))} />
      </Box>
      <Card>
        {items.length === 0 ? <Empty>You have not claimed any expenses yet.</Empty> : (
          <UrlTabs label="Claims by status" items={TABS.map((tab) => ({ ...tab, count: matching(items, tab.value, '').length || null }))}>
            {(status) => (
              <Stack spacing={1.5}>
                <TextField label="Search claims" type="search" value={search} onChange={(e) => setSearch(e.target.value)} size="small" sx={{ maxWidth: 320 }} />
                <ClaimTable claims={matching(items, status, search)} onEdit={setEditing} onWithdraw={setWithdrawing} />
              </Stack>
            )}
          </UrlTabs>
        )}
      </Card>
      {withdrawing && (
        <FormDialog
          title="Withdraw this claim?"
          description={`${str(withdrawing.values.description)}, ${formatMoney(num(withdrawing.values.amount))}. Finance is told not to pay it. To claim the money after all, send a new claim.`}
          submitLabel="Withdraw claim"
          busyLabel="Withdrawing…"
          danger
          onClose={() => setWithdrawing(null)}
          onSubmit={async () => {
            await withdrawClaim(org.slug, withdrawing.id);
            setWithdrawing(null);
            mine.reload();
          }}
        >
          <span />
        </FormDialog>
      )}
      {editing && (
        <ExpenseDialog
          claim={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            mine.reload();
          }}
        />
      )}
    </Stack>
  );
}

function ClaimTable({ claims, onEdit, onWithdraw }: Readonly<{ claims: PortalRecord[]; onEdit: (c: PortalRecord) => void; onWithdraw: (c: PortalRecord) => void }>) {
  const categories = useChoices('expense-claims', 'category');
  if (claims.length === 0) return <Empty>No claims here.</Empty>;
  return (
    <ScrollBox label="Claims">
      <Table size="small" aria-label="Claims">
        <TableHead>
          <TableRow>
            <TableCell>Claim</TableCell>
            <TableCell>Date spent</TableCell>
            <TableCell>Description</TableCell>
            <TableCell>Category</TableCell>
            <TableCell align="right">Amount</TableCell>
            <TableCell>Receipt</TableCell>
            <TableCell>Status</TableCell>
            <TableCell />
          </TableRow>
        </TableHead>
        <TableBody>
          {claims.map((c) => {
            const v = c.values;
            const paid = str(v.paidOn) && `Paid on ${formatDate(str(v.paidOn))}${str(v.paymentReference) ? `, ${str(v.paymentReference)}` : ''}`;
            return (
              <TableRow key={c.id}>
                <TableCell>{str(v.claimNumber) || '—'}</TableCell>
                <TableCell>{formatDate(str(v.date))}</TableCell>
                <TableCell>
                  {str(v.description)}
                  {str(v.merchant) && <Typography variant="caption" color="text.secondary" component="div">{str(v.merchant)}</Typography>}
                </TableCell>
                <TableCell>{categories.label(v.category)}</TableCell>
                <TableCell align="right">{formatMoney(num(v.amount))}</TableCell>
                <TableCell>{str(v.receipt) ? <Link href={str(v.receipt)} target="_blank" rel="noreferrer" aria-label={`Open the receipt of ${str(v.description)}`}>Open</Link> : 'Not attached'}</TableCell>
                <TableCell>
                  <Status value={v.status} rejected="Rejected" />
                  {str(v.managerDecision) && <Typography variant="caption" color="text.secondary" component="div">{`${str(v.managerBy)} ${str(v.managerDecision)} it${str(v.managerNote) ? `: ${str(v.managerNote)}` : ''}`}</Typography>}
                  {str(v.reviewNote) && <Typography variant="caption" color="text.secondary" component="div">Finance: {str(v.reviewNote)}</Typography>}
                  {paid && <Typography variant="caption" color="text.secondary" component="div">{paid}</Typography>}
                </TableCell>
                <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                  {canEdit(c) && (
                    <>
                      <Button size="small" onClick={() => onEdit(c)}>Edit</Button>
                      <Button size="small" color="inherit" onClick={() => onWithdraw(c)}>Withdraw</Button>
                    </>
                  )}
                </TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

const draftOf = (claim: PortalRecord | null, category: string) => {
  const v = claim?.values ?? {};
  return {
    description: str(v.description),
    date: claim ? str(v.date) : dates.todayKey(),
    category: claim ? str(v.category) : category,
    amount: String(num(v.amount) ?? ''),
    merchant: str(v.merchant),
    paymentMethod: str(v.paymentMethod),
    billNumber: str(v.billNumber),
    bill: (v.bill as FileValue | null | undefined) ?? null,
    notes: str(v.notes),
  };
};

export function ExpenseDialog({ claim, onClose, onDone }: Readonly<{ claim: PortalRecord | null; onClose: () => void; onDone: () => void }>) {
  const { org, session } = usePortal();
  const categories = useChoices('expense-claims', 'category');
  const methods = useChoices('expense-claims', 'paymentMethod');
  const [uploading, setUploading] = useState(false);
  const form = useSchemaForm(expenseSchema, {
    defaultValues: draftOf(claim, categories.initial('travel')),
    onSubmit: async (checked) => {
      const values = {
        ...checked,
        employee: str(claim?.values.employee) || session.user.email,
        // A link given before receipts were uploaded here; the server fills it from an uploaded one.
        receipt: str(claim?.values.receipt) || null,
        status: 'submitted',
      };
      if (claim) await request(recordApi(org.slug, 'expense-claims', claim.id), { method: 'PUT', body: { values, version: claim.version } });
      else await request(moduleApi(org.slug, 'expense-claims'), { method: 'POST', body: { values } });
      onDone();
    },
  });
  const row = { direction: { xs: 'column', sm: 'row' }, spacing: 1.5 } as const;

  return (
    <FormDialog title={claim ? 'Edit expense claim' : 'New expense claim'} submitLabel={claim ? 'Save' : 'Submit claim'} disabled={uploading} form={form} onClose={onClose}>
      <FormText name="description" label="What was it for" />
      <Stack {...row}>
        <FormDate name="date" label="Date spent" />
        <FormMoney name="amount" label="Amount" />
      </Stack>
      <FormSelect name="category" label="Category" options={categories.offered(str(claim?.values.category))} />
      <More title={t('Receipt file')} open>
        <FormUpload name="bill" label="Receipt" empty="Upload the receipt (image or PDF)" module="expense-claims" onBusy={setUploading} />
      </More>
      <More title={t('Payment details and notes')}>
        <FormSelect name="paymentMethod" label="Paid with" none="Not said" options={methods.offered(str(claim?.values.paymentMethod))} />
        <Stack {...row}>
          <FormText name="merchant" label="Paid to" />
          <FormText name="billNumber" label="Bill number" />
        </Stack>
        <FormText name="notes" label="Notes" multiline minRows={2} />
      </More>
    </FormDialog>
  );
}
