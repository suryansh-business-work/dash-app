/** Gift cards to print and cut out. Their codes are in the answer that made them and nowhere else. */
import { formatMoney, FormText, moneyLabel, FormDialog, request, rules, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { AMOUNT, amount, COUNT, count } from '../checks.ts';
import { Row, useShop } from '../common.tsx';
import { Barcode } from './Barcode.tsx';
import { LABELS, PrintDialog } from './PrintDialog.tsx';

export type Batch = { cards: Array<{ id: string; number: string; amount: number; code: string }>; shop: string; days: number; page: string | null };

const schema = y.object({ amount: amount().required(AMOUNT), quantity: count().required(COUNT), note: rules.text(200) });

export function PrintCards({ onMade, onClose }: Readonly<{ onMade: (batch: Batch) => void; onClose: () => void }>) {
  const { api } = useShop();
  const form = useSchemaForm(schema, {
    defaultValues: { amount: '', quantity: '10', note: '' },
    onSubmit: async ({ quantity, ...rest }) => onMade(await request<Batch>(`${api}/gift-cards/print`, { method: 'POST', body: { ...rest, quantity: Number(quantity) } })),
  });
  return (
    <FormDialog title="Gift cards to print" description="Each card gets a code of its own. It works once you recorded the payment of that card, so nobody can use one from the shelf." submitLabel="Make the cards" form={form} onClose={onClose}>
      <Row>
        <FormText name="amount" label={moneyLabel('Amount ({currency})')} size="small" required />
        <FormText name="quantity" label="How many" size="small" hint="1 to 100." />
      </Row>
      <FormText name="note" label="Note" size="small" hint="Only you see it, in the history of each card." />
    </FormDialog>
  );
}

export function PrintedCards({ batch, onClose }: Readonly<{ batch: Batch; onClose: () => void }>) {
  const confirm = useConfirm();
  const close = async () => {
    if (await confirm({ title: 'Are the cards printed?', message: 'Their codes are never shown again. Cards you did not print can only be cancelled.', confirmLabel: 'They are printed' })) onClose();
  };
  return (
    <PrintDialog title="Print the gift cards" onClose={() => void close()} tools={<Alert severity="warning">Print them or keep them as a PDF now: the codes are shown only here, only once. Whoever has the code of a sold card can use it.</Alert>}>
      <Box sx={{ ...LABELS, gridTemplateColumns: 'repeat(auto-fill, minmax(min(260px, 100%), 1fr))' }}>
        {batch.cards.map((c) => (
          <Box key={c.id} className="print-label" role="group" aria-label={c.number} sx={{ textAlign: 'center' }}>
            <Typography sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{batch.shop}</Typography>
            <Typography variant="body2">Gift card</Typography>
            <Typography variant="h2" component="p">{formatMoney(c.amount)}</Typography>
            <Typography sx={{ fontFamily: 'monospace', my: 1 }}>{c.code}</Typography>
            <Typography variant="caption" component="p" sx={{ overflowWrap: 'anywhere' }}>
              {[batch.page ? `Sign in and redeem it at ${batch.page}` : 'Redeem it in the shop.', batch.days > 0 && `Can be used for ${batch.days} days after it was bought.`].filter(Boolean).join(' ')}
            </Typography>
            <Barcode text={c.number} />
          </Box>
        ))}
      </Box>
    </PrintDialog>
  );
}
