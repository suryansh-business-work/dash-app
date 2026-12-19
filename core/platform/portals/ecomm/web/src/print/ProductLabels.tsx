/** Labels to stick on goods: the name, the price, the date it keeps until, and its code as a barcode, a QR code or both. */
import { Form, formatDate, formatMoney, FormNumber, FormSelect, FormSwitch, QrCode, rules, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import type { Level } from '../api.ts';
import { nameOf, Row } from '../common.tsx';
import { Barcode } from './Barcode.tsx';
import { LABELS, PrintDialog } from './PrintDialog.tsx';

export type Labelled = Pick<Level, 'variant' | 'name' | 'label' | 'sku' | 'barcode' | 'price' | 'stock' | 'batch' | 'expiresOn'>;
/** More would keep the browser busy for long. */
const MOST = 500;
const copiesSchema = y.object({ each: rules.whole(1, 100, 'Enter a whole number from 1 to 100.'), asStock: y.boolean().defined(), code: y.string().defined() });
const CODES = [{ value: 'barcode', label: 'Barcode' }, { value: 'qr', label: 'QR code' }, { value: 'both', label: 'Barcode and QR code' }];

function Label({ of, code }: Readonly<{ of: Labelled; code: string }>) {
  const text = of.barcode || of.sku;
  const small = [of.batch && `Batch ${of.batch}`, of.expiresOn && `Best before ${formatDate(of.expiresOn)}`].filter(Boolean).join(' · ');
  return (
    <Box className="print-label" role="group" aria-label={nameOf(of)}>
      <Box sx={{ display: 'flex', gap: 1, justifyContent: 'space-between' }}>
        <Box sx={{ minWidth: 0 }}>
          <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{nameOf(of)}</Typography>
          <Typography variant="body2">{formatMoney(of.price)}</Typography>
          {small && <Typography variant="caption" component="div">{small}</Typography>}
          {code === 'qr' && <Typography variant="caption" component="div" sx={{ overflowWrap: 'anywhere' }}>{text}</Typography>}
        </Box>
        {code !== 'barcode' && <QrCode text={text} size={84} />}
      </Box>
      {code !== 'qr' && <Barcode text={text} />}
    </Box>
  );
}

export function ProductLabels({ goods, onClose }: Readonly<{ goods: readonly Labelled[]; onClose: () => void }>) {
  const form = useSchemaForm(copiesSchema, { defaultValues: { each: '1', asStock: false, code: 'barcode' } });
  const { each, asStock, code } = form.watch();
  const copies = copiesSchema.isValidSync({ each, asStock, code }) ? Number(each) : 0;
  const labels = goods.flatMap((g) => Array.from({ length: asStock ? Math.max(0, g.stock) : copies }, (_, i) => <Label key={`${g.variant}-${i}`} of={g} code={code} />));
  const fits = labels.length <= MOST;
  return (
    <PrintDialog title="Product labels" onClose={onClose} disabled={!labels.length || !fits} tools={(
      <Form form={form} label="How many labels" spacing={1}>
        <Row>
          <FormNumber name="each" label="Labels of each" size="small" disabled={asStock} />
          <FormSelect name="code" label="Code on the label" size="small" options={CODES} />
          <FormSwitch name="asStock" label="As many as there are in stock" />
        </Row>
        {!fits && <Alert severity="warning">{`These are ${labels.length} labels. At most ${MOST} print at once.`}</Alert>}
        {labels.length === 0 && <Alert severity="info">No labels.</Alert>}
      </Form>
    )}>
      {fits && <Box sx={{ ...LABELS, gridTemplateColumns: 'repeat(auto-fill, minmax(190px, 1fr))' }}>{labels}</Box>}
    </PrintDialog>
  );
}
