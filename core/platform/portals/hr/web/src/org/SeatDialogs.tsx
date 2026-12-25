/** The dialogs of one seat: its details, what it pays, its scorecard and taking it away. */
import { FormDialog, formatMoney, FormNumber, FormRadio, FormRows, FormSelect, FormText, useChoices, useFormScope, useSchemaForm, y, t } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { createRecord, num, text, updateRecord, type Rec } from '../api.ts';
import { Row, More } from '../common.tsx';
import { KPI_EVERY, PAY_EVERY, PAY_KIND, picks, SEAT_KIND, SEAT_STATUS } from '../labels.ts';
import { PersonPicker } from '../people/PersonPicker.tsx';
import { EMPTY_SEAT, emptyKpi, emptyKra, emptyPay, ORG_LIMITS as L, paySchema, scorecardSchema, seatSchema, weightOf, type KraValues, type SeatPayValues, type SeatValues } from './schemas.ts';
import { krasOf, payOf, removeSeat, seatCost, type Removed } from './seat.ts';

const shown = (value: number | null | undefined): string => (typeof value === 'number' ? String(value) : '');

const seatValues = (seat: Rec | null): SeatValues => (seat ? {
  title: text(seat, 'title'), kind: text(seat, 'kind') || 'role', person: text(seat, 'person'), incomingName: text(seat, 'incomingName'),
  department: text(seat, 'department'), employmentType: text(seat, 'employmentType'), status: text(seat, 'status') || 'vacant',
  monthlyCost: shown(num(seat, 'monthlyCost')), sortOrder: shown(num(seat, 'sortOrder')), responsibilities: text(seat, 'responsibilities'), notes: text(seat, 'notes'),
} : EMPTY_SEAT);

/** Adds a seat under `parent` (null: at the top), or edits `seat`. */
export function SeatDialog({ org, structure, seat, parent, people, onClose, onDone }: Readonly<{
  org: string; structure: string; seat: Rec | null; parent: string | null; people: Rec[]; onClose: () => void; onDone: (rec: Rec) => void;
}>) {
  const employment = useChoices('team-seats', 'employmentType');
  const paid = !!seat && payOf(seat).length > 0;
  const form = useSchemaForm(seatSchema(paid), {
    defaultValues: seatValues(seat),
    onSubmit: async (values) => {
      const sent = { ...values, incomingName: values.person ? null : values.incomingName };
      onDone(await (seat ? updateRecord(org, 'team-seats', seat, sent) : createRecord(org, 'team-seats', { ...sent, structure, parent })));
    },
  });
  const { person, employmentType } = form.watch();
  return (
    <FormDialog title={seat ? 'Edit seat' : 'Add seat'} submitLabel={seat ? 'Save' : 'Add seat'} form={form} onClose={onClose}>
      <FormText name="title" label="Title" required />
      <PersonPicker name="person" label="Person" people={people} empty="Nobody yet" />
      {!person && <FormText name="incomingName" label="Who is joining" hint="Someone hired for this seat who is not on record yet." />}
      <More title={t('Role')}>
        <Row>
          <FormSelect name="kind" label="Kind" options={picks(SEAT_KIND)} />
          <FormSelect name="status" label="Status" options={picks(SEAT_STATUS)} />
        </Row>
        <Row>
          <FormText name="department" label="Department" />
          <FormSelect name="employmentType" label="Employment" none="Not set" options={employment.offered(employmentType)} />
        </Row>
      </More>
      <More title={t('Cost and order')}>
        <Row>
          <FormNumber name="monthlyCost" label="Monthly cost" disabled={paid} hint={paid ? 'Worked out from the pay of this seat.' : undefined} />
          <FormNumber name="sortOrder" label="Order" hint="Lower numbers come first." />
        </Row>
      </More>
      <More title={t('Notes')}>
        <FormText name="responsibilities" label="Responsibilities" multiline minRows={2} />
        <FormText name="notes" label="Notes" multiline minRows={2} />
      </More>
    </FormDialog>
  );
}

type EditProps = Readonly<{ org: string; seat: Rec; onClose: () => void; onDone: (rec: Rec) => void }>;

const payValues = (seat: Rec): SeatPayValues[] =>
  payOf(seat).map((l) => ({ label: l.label, kind: l.kind, every: l.every, amount: shown(l.amount), min: shown(l.min), max: shown(l.max), note: l.note ?? '' }));

function PayLine({ nameOf }: Readonly<{ nameOf: (field: string) => string }>) {
  const { watch } = useFormScope();
  const variable = watch(nameOf('kind')) === 'variable';
  return (
    <Stack spacing={1.5}>
      <Row>
        <FormText name={nameOf('label')} label="Name" required />
        <FormSelect name={nameOf('kind')} label="Type" options={picks(PAY_KIND)} />
      </Row>
      <Row>
        <FormNumber name={nameOf('amount')} label={variable ? 'Expected amount' : 'Amount'} required />
        <FormSelect name={nameOf('every')} label="Paid" options={picks(PAY_EVERY)}
          hint={watch(nameOf('every')) === 'unit' ? 'Per sale, lead or anything counted. Not part of the monthly cost.' : undefined} />
      </Row>
      {variable && (
        <Row>
          <FormNumber name={nameOf('min')} label="At least" />
          <FormNumber name={nameOf('max')} label="At most" />
        </Row>
      )}
      <FormText name={nameOf('note')} label="Note" />
    </Stack>
  );
}

/** What the seat pays, line by line; the monthly cost follows from it. */
export function PayDialog({ org, seat, onClose, onDone }: EditProps) {
  const costOf = (lines: ReadonlyArray<{ every: string; amount: string | number }>) => seatCost(lines.map((l) => ({ every: l.every, amount: Number(l.amount) || 0 })));
  const form = useSchemaForm(paySchema, {
    defaultValues: { lines: payValues(seat) },
    onSubmit: async ({ lines }) => onDone(await updateRecord(org, 'team-seats', seat, lines.length > 0
      ? { payLines: JSON.stringify(lines), monthlyCost: costOf(lines) }
      : { payLines: null, monthlyCost: null })),
  });
  return (
    <FormDialog title={`Pay of ${text(seat, 'title')}`} maxWidth="md" form={form} onClose={onClose} description="What this seat is budgeted to pay. It does not change anyone’s salary.">
      <FormRows name="lines" label="Pay" newRow={emptyPay} max={L.payLinesMax} addLabel="Add pay">{(nameOf) => <PayLine nameOf={nameOf} />}</FormRows>
      <Typography aria-live="polite">Monthly cost: <b>{formatMoney(costOf(form.watch('lines')))}</b></Typography>
    </FormDialog>
  );
}

const kraValues = (seat: Rec): KraValues[] => krasOf(seat).map((k) => ({
  title: k.title, description: k.description ?? '', weight: shown(k.weight),
  kpis: k.kpis.map((p) => ({ name: p.name, unit: p.unit ?? '', target: shown(p.target), every: p.every, weight: shown(p.weight) })),
}));

function Weights({ of, name }: Readonly<{ of: string; name: string }>) {
  const rows = useFormScope().watch(name);
  if (rows.length === 0) return null;
  return <Typography variant="body2" color="text.secondary" aria-live="polite">{`${of}: ${weightOf(rows)} of 100`}</Typography>;
}

type NameOf = (field: string) => string;

const KpiFields = ({ nameOf }: Readonly<{ nameOf: NameOf }>) => (
  <Stack spacing={1.5}>
    <Row>
      <FormText name={nameOf('name')} label="Name" required />
      <FormNumber name={nameOf('weight')} label="Weight" required />
    </Row>
    <Row>
      <FormNumber name={nameOf('target')} label="Target" />
      <FormText name={nameOf('unit')} label="Unit" hint="Such as deals or %." />
    </Row>
    <FormSelect name={nameOf('every')} label="Measured" options={picks(KPI_EVERY)} />
  </Stack>
);

const KraFields = ({ nameOf }: Readonly<{ nameOf: NameOf }>) => (
  <Stack spacing={1.5}>
    <Row>
      <FormText name={nameOf('title')} label="Title" required />
      <FormNumber name={nameOf('weight')} label="Weight" required />
    </Row>
    <FormText name={nameOf('description')} label="Description" multiline minRows={2} />
    <FormRows name={nameOf('kpis')} label="KPI" newRow={emptyKpi} max={L.kpisMax} addLabel="Add KPI">{(of) => <KpiFields nameOf={of} />}</FormRows>
    <Weights of="KPI weights" name={nameOf('kpis')} />
  </Stack>
);

/** The seat's key result areas with the KPIs that measure each; the weights add up to 100 on both levels. */
export function ScorecardDialog({ org, seat, onClose, onDone }: EditProps) {
  const form = useSchemaForm(scorecardSchema, {
    defaultValues: { kras: kraValues(seat) },
    onSubmit: async ({ kras }) => onDone(await updateRecord(org, 'team-seats', seat, { kras: kras.length > 0 ? JSON.stringify(kras) : null })),
  });
  return (
    <FormDialog title={`Scorecard of ${text(seat, 'title')}`} maxWidth="md" form={form} onClose={onClose} description="What this seat is responsible for and how it is measured.">
      <FormRows name="kras" label="Key result area" newRow={emptyKra} max={L.krasMax} addLabel="Add key result area" reorderable>{(nameOf) => <KraFields nameOf={nameOf} />}</FormRows>
      <Weights of="Weights of the key result areas" name="kras" />
    </FormDialog>
  );
}

const seats = (n: number) => (n === 1 ? '1 seat' : `${n} seats`);
const removeSchema = y.object({ under: y.string().required() });

/** Takes a seat away. `direct` seats report to it; `below` counts everyone under it. */
export function RemoveSeatDialog({ org, seat, parent, direct, below, onClose, onDone }: Readonly<{
  org: string; seat: Rec; parent?: Rec; direct: number; below: number; onClose: () => void; onDone: (withTeam: boolean, answer: Removed) => void;
}>) {
  const form = useSchemaForm(removeSchema, {
    defaultValues: { under: 'move' },
    onSubmit: async ({ under }) => onDone(under === 'remove', await removeSeat(org, seat.id, under === 'remove')),
  });
  return (
    <FormDialog title={`Remove ${text(seat, 'title')}?`} submitLabel="Remove" busyLabel="Removing…" danger maxWidth="xs" form={form} onClose={onClose}
      description="Nobody’s employee record changes. Undo brings it back while this team stays open.">
      {direct > 0 && (
        <FormRadio name="under" label="The seats under it" options={[
          { value: 'move', label: `Move the ${seats(direct)} under it ${parent ? `to ${text(parent, 'title')}` : 'to the top'}` },
          { value: 'remove', label: `Remove ${below === 1 ? 'the seat' : `all ${below} seats`} under it too` },
        ]} />
      )}
    </FormDialog>
  );
}
