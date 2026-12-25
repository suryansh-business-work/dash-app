/** The menu to order from, and what was chosen so far: the same for the team and for a guest at a table. */
import { Card, Form, formatMoney, FormCheckboxes, FormNumber, FormSelect, FormSubmit, FormText, rules, StatusChip, useSchemaForm, y } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Category, Choice, Dish } from './api.ts';

export type Picked = { dish: string; what: string; quantity: number; choices: string[]; note: string; price: number };

/** What the server takes of a chosen dish: it knows the prices by itself. */
export const lines = (picked: Picked[]) => picked.map(({ dish, quantity, choices, note }) => ({ dish, quantity, choices, note }));

const many = 'Use 1 to 500.';
export const pickSchema = y.object({
  one: y.array(y.string().required('Choose one.')).required(), any: y.array(y.string().required()).required(),
  quantity: rules.whole(1, 500, many).required(many), note: rules.text(200),
});

function PickForm({ dish, currency, onAdd, onClose }: Readonly<{ dish: Dish; currency?: string; onAdd: (p: Picked) => void; onClose: () => void }>) {
  const sizes = dish.groups.filter((g) => g.one);
  const extras = dish.groups.filter((g) => !g.one).flatMap((g) => g.choices);
  const form = useSchemaForm(pickSchema, {
    defaultValues: { one: sizes.map((g) => g.choices[0]!.id), any: [], quantity: '1', note: '' },
    onSubmit: async (v) => {
      const chosen = [...sizes.flatMap((g) => g.choices).filter((c) => v.one.includes(c.id)), ...extras.filter((c) => v.any.includes(c.id))];
      const names = chosen.map((c) => c.name).join(', ');
      onAdd({
        dish: dish.id, what: names ? `${dish.name} (${names})` : dish.name, quantity: v.quantity, choices: chosen.map((c) => c.id), note: v.note,
        price: Math.max(dish.price + chosen.reduce((sum, c) => sum + c.price, 0), 0),
      });
      onClose();
    },
  });
  const options = (choices: Choice[]) => choices.map((c) => ({ value: c.id, label: c.price ? `${c.name} (${c.price > 0 ? '+' : ''}${formatMoney(c.price, currency)})` : c.name }));
  return (
    <Card title={dish.name}>
      <Form form={form} label={`Add ${dish.name}`}>
        {sizes.map((g, i) => <FormSelect key={g.name} name={`one.${i}`} label={g.name} required options={options(g.choices)} />)}
        {extras.length > 0 && <FormCheckboxes name="any" label="Extras" options={options(extras)} />}
        <FormNumber name="quantity" label="How many" required />
        <FormText name="note" label="For the kitchen" />
        <Stack direction="row" spacing={1}><FormSubmit>Add it</FormSubmit><Button color="inherit" onClick={onClose}>Back to the menu</Button></Stack>
      </Form>
    </Card>
  );
}

const DIETS: Readonly<Record<string, string>> = { veg: 'Vegetarian', egg: 'With egg', meat: 'Non-vegetarian', vegan: 'Vegan' };

/** The menu by category; choosing a dish asks for its size, extras and how many. */
export function MenuList({ categories, org, currency, onAdd }: Readonly<{ categories: Category[]; org: string; currency?: string; onAdd: (p: Picked) => void }>) {
  const [open, setOpen] = useState<Dish | null>(null);
  if (open) return <PickForm dish={open} currency={currency} onAdd={onAdd} onClose={() => setOpen(null)} />;
  if (categories.length === 0) return <Typography color="text.secondary">Nothing is on this menu yet.</Typography>;
  return categories.map((c) => (
    <Card key={c.id} title={c.name}>
      <Stack component="ul" aria-label={c.name} sx={{ listStyle: 'none', m: 0, p: 0, gap: 1.5 }}>
        {c.dishes.map((d) => (
          <Stack key={d.id} component="li" direction="row" sx={{ gap: 1.5, alignItems: 'center', opacity: d.now ? 1 : 0.6 }}>
            {d.photo && <Box component="img" src={`/api/public/dine/${org}/photo/${d.photo}`} alt="" loading="lazy" sx={{ width: 64, height: 64, objectFit: 'cover', borderRadius: 1 }} />}
            <Box sx={{ flex: 1, minWidth: 0 }}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}><Typography sx={{ fontWeight: 600 }}>{d.name}</Typography>{d.popular && <StatusChip label="Popular" tone="info" />}</Stack>
              <Typography variant="body2" color="text.secondary">{[DIETS[d.diet], d.description].filter(Boolean).join('. ')}</Typography>
            </Box>
            <span>{formatMoney(d.price, currency)}</span>
            {d.now ? <Button aria-label={`Add ${d.name}`} onClick={() => setOpen(d)}>Add</Button> : <Typography variant="body2">Not now</Typography>}
          </Stack>
        ))}
      </Stack>
    </Card>
  ));
}

/** What was chosen, with a way to take each off. */
export function Chosen({ picked, currency, onChange }: Readonly<{ picked: Picked[]; currency?: string; onChange: (next: Picked[]) => void }>) {
  return (
    <Stack spacing={1}>
      <Stack component="ul" aria-label="Chosen" sx={{ listStyle: 'none', m: 0, p: 0, gap: 0.5 }}>
        {picked.map((p, i) => (
          <Stack key={`${p.dish}-${i}`} component="li" direction="row" sx={{ gap: 1, alignItems: 'center' }}>
            <Box sx={{ flex: 1, minWidth: 0 }}>{p.quantity} × {p.what}{p.note && <Typography variant="body2" color="text.secondary">{p.note}</Typography>}</Box>
            <span>{formatMoney(p.price * p.quantity, currency)}</span>
            <Button size="small" color="inherit" aria-label={`Take off ${p.what}`} onClick={() => onChange(picked.filter((_, at) => at !== i))}>Take off</Button>
          </Stack>
        ))}
      </Stack>
      <Typography role="status" sx={{ fontWeight: 650 }}>Dishes: {formatMoney(picked.reduce((sum, p) => sum + p.price * p.quantity, 0), currency)}</Typography>
    </Stack>
  );
}
