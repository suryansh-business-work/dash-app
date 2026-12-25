/** What the shop answers about a parcel nobody took: try again on a day, with a word for the courier, or bring it back. */
import { notifySuccess, request } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { Order } from '../api.ts';
import { AskDialog, useShop, type Ask } from '../common.tsx';

const NOTE: Ask = { key: 'note', label: 'A word for the courier', kind: 'long', help: 'Such as a landmark, another phone number or the best time.' };
const ANSWERS = {
  retry: { button: 'Try again', title: 'Try to deliver again', asks: [{ key: 'date', label: 'On which day', kind: 'day', help: 'Left empty, the courier chooses.' }, NOTE] as Ask[], done: 'The courier was asked to try again.' },
  return: { button: 'Bring it back', title: 'Bring the parcel back', asks: [NOTE], done: 'The courier was asked to bring it back.' },
};
type Kind = keyof typeof ANSWERS;

/** `path` is the order's address: the desk's own, or the one a seller reads it at. */
export function AnswerButtons<T = Order>({ id, path, n, number, onAnswered }: Readonly<{ id: string; path?: string; n: number; number: string; onAnswered: (order: T) => void }>) {
  const { api } = useShop();
  const [open, setOpen] = useState<Kind | null>(null);
  return (
    <>
      {(Object.keys(ANSWERS) as Kind[]).map((kind) => (
        <Button key={kind} size="small" variant="outlined" color="inherit" aria-label={`${ANSWERS[kind].button}: ${number}`} onClick={() => setOpen(kind)}>{ANSWERS[kind].button}</Button>
      ))}
      {open && (
        <AskDialog title={`${ANSWERS[open].title}: ${number}`} submitLabel={ANSWERS[open].button} asks={ANSWERS[open].asks} onClose={() => setOpen(null)}
          description={open === 'return' ? 'The courier may charge for the way back. The order stays open until the parcel is here.' : undefined}
          onSubmit={async (values) => {
            const order = await request<T>(`${path ?? `${api}/orders/${id}`}/parcel/${open}?n=${n}`, { method: 'POST', body: values });
            notifySuccess(ANSWERS[open].done);
            onAnswered(order);
          }} />
      )}
    </>
  );
}
