/** What the pages of the Fleet portal share: how a status looks, directions, and the form that finishes a stop. */
import {
  formatMoney, FormDialog, FormFile, FormSelect, FormText, RecordChoice, rules, useSchemaForm, y, type FormOption, type PortalRecord, type Tone,
} from '@dashapp/platform-ui';
import Typography from '@mui/material/Typography';

const TONES: Readonly<Record<string, Tone>> = {
  new: 'warn', offered: 'info', assigned: 'info', 'picked-up': 'info', delivered: 'good', failed: 'bad', cancelled: 'bad', waiting: 'warn', arrived: 'info', done: 'good', on: 'good', open: 'info', accepted: 'good', declined: 'bad', expired: 'warn',
};
/** A record's choice as a coloured label. */
export const Choice = ({ module = 'jobs', ...props }: Readonly<{ module?: string; field?: string; value: unknown }>) => <RecordChoice module={module} tones={TONES} {...props} />;

export const num = (r: PortalRecord, key: string) => Number(r.values[key] ?? 0);
export const text = (r: PortalRecord, key: string) => String(r.values[key] ?? '');

/** Google Maps with the way there: to the point when it is known, else to the address. */
export const wayTo = (r: PortalRecord) => `https://www.google.com/maps/dir/?${new URLSearchParams({ api: '1', destination: r.values.lat == null ? text(r, 'address') : `${num(r, 'lat')},${num(r, 'lng')}` }).toString()}`;

const METHODS: FormOption[] = [{ value: 'cash', label: 'Cash' }, { value: 'upi', label: 'UPI' }, { value: 'card', label: 'Card' }];

/** What the form asks: a rider proves the delivery with `proof`, the team (`team`) does not. */
export const finishSchema = (cod: number, proof: string) => y.object({
  method: cod > 0 ? y.string().required('Choose how it was paid.') : y.string().default(''),
  code: proof === 'code' ? rules.text(10).required('Ask the customer for the code.') : rules.text(10),
  file: y.array().default([]).test('file', 'Add the photo.', (files) => !['photo', 'signature'].includes(proof) || files.length > 0),
  receivedBy: rules.text(200),
});
export const failSchema = y.object({ why: rules.text(200).required('Say why.') });

export type Finish = (stop: PortalRecord, body: object, done: string) => Promise<boolean>;
/** As the server takes them (`portal.json`). */
const PICTURES = ['image/png', 'image/jpeg', 'image/webp'];
type Dialog = Readonly<{ stop: PortalRecord; finish: Finish; onClose: () => void }>;

/** The proof a drop needs: without a phone nobody got a code, so a photo stands in for it. */
export const proofOf = (stop: PortalRecord, rule: string) => (rule === 'code' && !stop.values.phone ? 'photo' : rule);

export function DoneDialog({ stop, proof, finish, onClose }: Dialog & { proof: string }) {
  const cod = num(stop, 'cod');
  const form = useSchemaForm(finishSchema(cod, proof), {
    defaultValues: { method: cod > 0 ? 'cash' : '', code: '', file: [], receivedBy: '' },
    onSubmit: async ({ file, ...v }) => {
      const body = { ...v, status: 'done', collected: cod, ...(file.length > 0 && { [proof]: file[0] }) };
      if (await finish(stop, body, 'It is delivered.')) onClose();
    },
  });
  return (
    <FormDialog title={`Delivered to ${text(stop, 'name')}?`} form={form} submitLabel="It is delivered" onClose={onClose}>
      {cod > 0 && <Typography>Collect {formatMoney(cod)}.</Typography>}
      {cod > 0 && <FormSelect name="method" label="Paid by" required options={METHODS} />}
      {proof === 'code' && <FormText name="code" label="Code of the customer" required hint="They got four digits when you picked it up." />}
      {proof === 'photo' && <FormFile name="file" label="Photo of the delivery" required accept={PICTURES} />}
      {proof === 'signature' && <FormFile name="file" label="Photo of the signature" required accept={PICTURES} />}
      <FormText name="receivedBy" label="Who took it" />
    </FormDialog>
  );
}

export function FailDialog({ stop, finish, onClose }: Dialog) {
  const form = useSchemaForm(failSchema, { defaultValues: { why: '' }, onSubmit: async (v) => { if (await finish(stop, { ...v, status: 'failed' }, 'Noted.')) onClose(); } });
  return <FormDialog title={`What went wrong at ${text(stop, 'name')}?`} form={form} submitLabel="It failed" danger onClose={onClose}><FormText name="why" label="Why" required hint="Nobody home, refused, wrong address." /></FormDialog>;
}
