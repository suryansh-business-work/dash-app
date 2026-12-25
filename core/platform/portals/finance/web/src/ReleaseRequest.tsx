/**
 * A release request: several payees asked to be paid together, with the agreed terms and how each amount is made up.
 * Finance approves all of it at once (or each payee alone, from the lists), and keeps the bills with each payee.
 */
import {
  DetailDrawer, errorMessage, FieldInput, formatDate, formatDateTime, FormDate, formatMoney, FormDialog, FormMoney, FormRows, FormSelect, FormText, KeyValues, notifyError, notifySuccess, PanelSection, rules, useApi, useChoices, useFormScope, usePortal, useSchemaForm, y, type FileValue, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { num, str } from './api.ts';
import { newRequestId } from './billing.ts';
import { FileLinks, Loaded, Status, Tiles, useManager } from './common.tsx';
import { approveReleases, askReleases, releasePath, saveProof, type Part, type ReleasePage } from './desk.ts';
import { Two } from './Dialogs.tsx';
import { askSchema, words } from './schemas.ts';

const APPROVE = y.object({ note: words('Say why these are right.', 1000), fundingNote: rules.text(2000) });

// ---- Asking ----

type PartDraft = { label: string; amount: string | number };
/** What a payee's parts come to together. */
const sumOf = (parts: readonly PartDraft[]) => Math.round(parts.reduce((sum, p) => sum + (Number(p.amount) || 0), 0) * 100) / 100;

export function AskDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (request: string) => void }>) {
  const { org } = usePortal();
  const kinds = useChoices('payouts', 'kind');
  const blank = () => ({ payee: '', payeeEmail: '', kind: kinds.initial('partner'), description: '', collected: '', gross: '', commission: '', tax: '', amount: '', breakdown: [] as PartDraft[] });
  const [requestId] = useState(newRequestId);
  const form = useSchemaForm(askSchema, {
    defaultValues: { title: '', terms: '', periodStart: '', periodEnd: '', rows: [blank()] },
    onSubmit: async ({ rows, ...head }) => {
      const page = await askReleases(org.slug, { ...head, requestId, rows: rows.map((r) => ({ ...r, collected: r.collected ?? null, gross: r.gross ?? null, commission: r.commission ?? null, tax: r.tax ?? null, amount: r.amount ?? sumOf(r.breakdown) })) });
      onDone(page.request);
    },
  });
  return (
    <FormDialog form={form} title="Ask for releases" description="One request for everyone who is paid together. Each payee becomes a release of their own." submitLabel="Ask for them" maxWidth="md" onClose={onClose}>
      <FormText name="title" label="Name of the request" hint={'Like "Workshops in December".'} />
      <FormRows name="rows" label="Payees" newRow={blank} min={1} max={100} addLabel="Add a payee" rowTitle={(r, i) => r.payee || `Payee ${i + 1}`}>
        {(nameOf) => <PayeeFields nameOf={nameOf} kinds={kinds.offered()} />}
      </FormRows>
      <MoreFields title={t('Period and terms')}>
        <Stack spacing={2}>
          <Two>
            <FormDate name="periodStart" label="Period from" />
            <FormDate name="periodEnd" label="Period to" />
          </Two>
          <FormText name="terms" label="Agreed terms" hint="What the payees agreed to, in a few lines." multiline minRows={2} />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

function PayeeFields({ nameOf, kinds }: Readonly<{ nameOf: (field: string) => string; kinds: Array<{ value: string; label: string }> }>) {
  const parts = useFormScope().watch(nameOf('breakdown')) as PartDraft[];
  return (
    <Stack spacing={2}>
      <Two>
        <FormText name={nameOf('payee')} label="Payee" />
        <FormSelect name={nameOf('kind')} label="Payee type" options={kinds} />
        {parts.length > 0
          ? <TextField label="Amount" value={formatMoney(sumOf(parts))} helperText="The parts together." disabled fullWidth />
          : <FormMoney name={nameOf('amount')} label="Amount" />}
      </Two>
      <MoreFields title={t('Contact and description')}>
        <Stack spacing={2}>
          <Two>
            <FormText name={nameOf('payeeEmail')} label="Payee email" />
            <FormText name={nameOf('description')} label="For" />
          </Two>
        </Stack>
      </MoreFields>
      <MoreFields title={t('How the amount is made up')}>
        <Stack spacing={2}>
          <Two>
            <FormMoney name={nameOf('collected')} label="Collected" hint="What their work brought in, when you know it." />
            <FormMoney name={nameOf('gross')} label="Earned" hint="Before commission and tax. They see it in their statement." />
            <FormMoney name={nameOf('commission')} label="Commission" hint="Empty: the partner’s own share, or your default when it is on. 0 keeps nothing." />
            <FormMoney name={nameOf('tax')} label="Tax kept back" />
          </Two>
          <FormRows name={nameOf('breakdown')} label="Parts" newRow={(): PartDraft => ({ label: '', amount: '' })} addLabel="Add a part" rowTitle={(_, i) => `Part ${i + 1}`}>
            {(part) => (
              <Two>
                <FormText name={part('label')} label="Part" />
                <FormMoney name={part('amount')} label="Part amount" hint="Below 0 for a deduction." />
              </Two>
            )}
          </FormRows>
        </Stack>
      </MoreFields>
    </Stack>
  );
}

// ---- One request ----

export function ReleaseDrawer({ id, onClose, onChange }: Readonly<{ id: string; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const page = useApi<ReleasePage>(releasePath(org.slug, id));
  const [approving, setApproving] = useState(false);
  const [left, setLeft] = useState<Array<{ id: string; payee: string; why: string }>>([]);
  const changed = () => { page.reload(); onChange(); };
  const d = page.data;
  return (
    <DetailDrawer
      open width="md" onClose={onClose} title={d?.title || 'Release request'} subtitle={d ? `Asked ${formatDateTime(d.createdAt)} by ${d.createdBy}` : undefined}
      footer={manager && d && d.waiting > 0 && <Button size="small" variant="contained" color="inherit" onClick={() => setApproving(true)}>Approve all that wait</Button>}
    >
      <Loaded from={page}>
        {(p) => (
          <Stack spacing={2}>
            {left.length > 0 && <Alert severity="warning">{left.map((l) => <div key={l.id}>{`${l.payee} is not approved: ${l.why}`}</div>)}</Alert>}
            <Tiles items={[['Asked for', formatMoney(p.totals.asked)], ['Approved', formatMoney(p.totals.approved)], ['To pay', formatMoney(p.totals.toPay)], ['Paid', formatMoney(p.totals.paid)], ...(p.totals.inWallet > 0 ? [['In wallets', formatMoney(p.totals.inWallet)] as [string, string]] : [])]} />
            <KeyValues items={[['Period from', p.periodStart && formatDate(p.periodStart)], ['Period to', p.periodEnd && formatDate(p.periodEnd)], ['Agreed terms', p.terms]]} />
            <PanelSection title="Payees">
              <Stack spacing={2.5}>{p.rows.map((r) => <PayeePart key={r.record.id} record={r.record} parts={r.breakdown} onChange={changed} />)}</Stack>
            </PanelSection>
          </Stack>
        )}
      </Loaded>
      {approving && d && (
        <ApproveDialog page={d} onClose={() => setApproving(false)} onDone={(approved, others) => { setApproving(false); setLeft(others); notifySuccess(`Approved: ${approved}.`); changed(); }} />
      )}
    </DetailDrawer>
  );
}

const CLOSED = ['paid', 'rejected'];
const SPLIT = [['gross', 'Earned'], ['commission', 'Commission kept'], ['tax', 'Tax kept back']] as const;

/** One payee of a request: the parts of the amount, its status and its files. */
function PayeePart({ record: r, parts, onChange }: Readonly<{ record: PortalRecord; parts: Part[]; onChange: () => void }>) {
  const { org, definition } = usePortal();
  const manager = useManager();
  const files = definition.modules.find((m) => m.id === 'payouts')!.fields.find((f) => f.key === 'evidence')!;
  const v = r.values;
  const save = async (evidence: FileValue[]) => {
    try {
      await saveProof(org.slug, r, evidence);
      onChange();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <Box component="section" aria-label={str(v.payee)}>
      <Stack direction="row" useFlexGap spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="subtitle2" component="h4">{str(v.payee)}</Typography>
        <Status value={v.status} />
        <Typography variant="body2" sx={{ ml: 'auto' }}>{formatMoney(num(v.approvedAmount) ?? num(v.amountRequested))}</Typography>
      </Stack>
      {str(v.description) && <Typography variant="body2" color="text.secondary">{str(v.description)}</Typography>}
      {[...parts, ...SPLIT.filter(([key]) => num(v[key])).map(([key, label]) => ({ label, amount: num(v[key])! }))].map((p, i) => (
        <Stack key={i} direction="row" sx={{ justifyContent: 'space-between' }}><Typography variant="body2">{p.label}</Typography><Typography variant="body2">{formatMoney(p.amount)}</Typography></Stack>
      ))}
      {str(v.approvalReason) && <Typography variant="body2" sx={{ mt: 0.5 }}>{`Reason: ${str(v.approvalReason)}`}</Typography>}
      <Box sx={{ mt: 1 }}>
        {manager && !CLOSED.includes(str(v.status))
          ? <FieldInput field={files} module="payouts" value={(v.evidence ?? []) as FileValue[]} onChange={(next) => void save(next as FileValue[])} />
          : <FileLinks files={(v.evidence ?? []) as FileValue[]} />}
      </Box>
    </Box>
  );
}

function ApproveDialog({ page, onClose, onDone }: Readonly<{ page: ReleasePage; onClose: () => void; onDone: (approved: number, left: Array<{ id: string; payee: string; why: string }>) => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(APPROVE, {
    defaultValues: { note: '', fundingNote: '' },
    onSubmit: async (values) => {
      const answer = await approveReleases(org.slug, page.request, values);
      onDone(answer.approved, answer.left);
    },
  });
  return (
    <FormDialog
      form={form} title={`Approve ${page.waiting} ${page.waiting === 1 ? 'release' : 'releases'}`} submitLabel="Approve all" onClose={onClose}
      description="Each one is approved in full, by the same rules as alone. One that may not be approved stays and says why."
    >
      <FormText name="note" label="Reason" multiline minRows={2} />
      <FormText name="fundingNote" label="Who funds a shortfall" hint="Needed when one asks for more than was collected." multiline minRows={2} />
    </FormDialog>
  );
}
