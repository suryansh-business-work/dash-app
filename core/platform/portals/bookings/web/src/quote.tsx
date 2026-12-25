/** What a booking costs, asked again whenever the wish changes. */
import { ApiError, errorMessage, useDebounced } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import type { Quote } from './api.ts';
import { people } from './common.tsx';

type Answer = { wish: string; quote: Quote | null; problem: string; coupon: string };

/** `wish` null: not enough is chosen to ask. */
export function useQuote(ask: (wish: unknown) => Promise<Quote>, wish: object | null) {
  const body = useDebounced(wish ? JSON.stringify(wish) : '', 300);
  const [answer, setAnswer] = useState<Answer | null>(null);
  useEffect(() => {
    if (!body) return undefined;
    let current = true;
    // An older question may be answered after a newer one.
    const tell = (next: Omit<Answer, 'wish'>) => { if (current) setAnswer({ wish: body, ...next }); };
    ask(JSON.parse(body)).then(
      (quote) => tell({ quote, problem: '', coupon: '' }),
      (error: unknown) => {
        const coupon = error instanceof ApiError ? error.fields.coupon ?? '' : '';
        tell({ quote: null, coupon, problem: coupon ? '' : errorMessage(error) });
      },
    );
    return () => { current = false; };
    // `ask` is made anew with every render.
  }, [body]);
  return body && answer?.wish === body ? answer : null;
}

export function Price({ answer, money }: Readonly<{ answer: ReturnType<typeof useQuote>; money: (amount: number) => string }>) {
  if (answer?.problem) return <Alert severity="warning">{answer.problem}</Alert>;
  const q = answer?.quote;
  if (!q) return null;
  const how = [q.people > 1 && `${money(q.each)} × ${people(q.people)}`, q.rule, q.discount > 0 && `${money(q.discount)} off with ${q.coupon}`].filter(Boolean).join(' · ');
  return (
    <div role="status">
      <Typography sx={{ fontWeight: 650, fontSize: '1.125rem' }}>{q.total > 0 ? `Price: ${money(q.total)}` : 'Nothing to pay'}</Typography>
      {how && <Typography variant="body2" color="text.secondary">{how}</Typography>}
      {q.fee > 0 && <Typography variant="body2" color="text.secondary">With the cleaning fee: {money(q.fee)}</Typography>}
      {q.tax > 0 && <Typography variant="body2" color="text.secondary">{`${money(q.tax)} of it is tax (${q.taxRate}%).`}</Typography>}
      {q.now > 0 && q.now < q.total && <Typography variant="body2" color="text.secondary">{money(q.now)} of it now, the rest at the visit.</Typography>}
    </div>
  );
}
