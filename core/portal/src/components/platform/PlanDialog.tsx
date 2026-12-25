import Add from '@mui/icons-material/Add';
import DeleteOutline from '@mui/icons-material/DeleteOutlineOutlined';
import { Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, FormControlLabel, IconButton, Stack, Switch, TextField, Typography } from '@mui/material';
import { Controller, useFieldArray } from 'react-hook-form';
import { PLAN_CURRENCIES, typedPrice, type Plan } from '../../../server/platform/planRules.ts';
import type { PlanInput } from '../../../server/platform/planSchemas.ts';
import { api } from '../../api.ts';
import { orNull, planForm } from '../../forms/plan.ts';
import { ChoiceField } from '../account/ChoiceField.tsx';
import { useAccountForm } from '../account/useAccountForm.ts';
import { FormError } from '../login/fields.tsx';
import { PortalPicker } from './PortalPicker.tsx';
import type { Catalog } from './shared.tsx';

const NEW: PlanInput = { name: '', description: '', interval: 'month', prices: [], trialDays: 14, seats: null, portals: null, aiMonthlyUsd: null, offered: true, version: 0 };
const currencies = PLAN_CURRENCIES.map((value) => ({ value, label: value }));

type Props = Readonly<{ plan: Plan | null; catalog: Catalog; onClose: () => void; onSaved: () => void }>;

/** A new plan, or changing one that organizations may already have. */
export function PlanDialog({ plan, catalog, onClose, onSaved }: Props) {
  const start: PlanInput = plan ? { ...NEW, ...plan, prices: plan.prices.map((price) => ({ currency: price.currency, amount: typedPrice(price) })) } : NEW;
  const { form, field, errorOf, problem, busy, onSubmit } = useAccountForm<PlanInput>(planForm, start, async (values) => {
    await api(plan ? `/platform/plans/${plan.id}` : '/platform/plans', { method: plan ? 'PUT' : 'POST', body: values });
    onSaved();
  });
  const prices = useFieldArray({ control: form.control, name: 'prices' });
  const once = form.formState.errors.prices?.root?.message ?? form.formState.errors.prices?.message;
  const free = PLAN_CURRENCIES.find((currency) => !form.watch('prices').some((price) => price.currency === currency));
  const count = (name: 'trialDays' | 'seats' | 'aiMonthlyUsd', hint: string) => ({ ...field(name, hint), ...form.register(name, { setValueAs: orNull }), type: 'number', fullWidth: true });
  return (
    <Dialog open onClose={() => !busy && onClose()} fullWidth maxWidth="sm" aria-labelledby="plan-title">
      <form onSubmit={onSubmit} noValidate>
        <DialogTitle id="plan-title">{plan ? `Change ${plan.name}` : 'New plan'}</DialogTitle>
        <DialogContent>
          <Stack spacing={2.5} sx={{ pt: 1 }}>
            {plan && <Typography variant="body2" color="text.secondary">Organizations that have this plan get the new limits at once. A price paid online stays the same until they choose the plan again.</Typography>}
            <TextField label="Name" {...field('name')} />
            <TextField label="Description" multiline minRows={2} {...field('description', 'What it is for, shown to whoever chooses a plan')} />
            <ChoiceField label="Paid every" choices={[{ value: 'month', label: 'Month' }, { value: 'year', label: 'Year' }]} {...field('interval')} />
            <Stack spacing={1.5}>
              <Typography variant="subtitle2">Prices</Typography>
              {prices.fields.map((row, i) => (
                <Box key={row.id} sx={{ display: 'flex', gap: 1, alignItems: 'flex-start' }}>
                  <Box sx={{ width: 110, flexShrink: 0 }}><ChoiceField label={`Currency ${i + 1}`} fullWidth choices={currencies} {...field(`prices.${i}.currency`)} /></Box>
                  <TextField label={`Price ${i + 1}`} fullWidth slotProps={{ htmlInput: { inputMode: 'decimal' } }} {...field(`prices.${i}.amount`)} />
                  <IconButton aria-label={`Remove price ${i + 1}`} onClick={() => prices.remove(i)} sx={{ mt: 0.5, width: 44, height: 44 }}><DeleteOutline /></IconButton>
                </Box>
              ))}
              {once && <Typography variant="caption" color="error">{once}</Typography>}
              {free && <Box><Button startIcon={<Add />} onClick={() => prices.append({ currency: free, amount: '' })}>Add a price</Button></Box>}
            </Stack>
            <TextField label="Trial days" {...count('trialDays', '0: no trial')} />
            <TextField label="People" {...count('seats', 'Empty: no limit')} />
            <TextField label="AI spending a month, in US dollars" {...count('aiMonthlyUsd', 'Empty: no cap')} />
            <Controller control={form.control} name="portals" render={({ field: { value, onChange } }) => (
              <Stack spacing={1}>
                <FormControlLabel sx={{ minHeight: 44 }} control={<Switch checked={value === null} onChange={(_, all) => onChange(all ? null : ['admin'])} />} label="Every portal, also new ones" />
                {value !== null && <PortalPicker catalog={catalog} value={value} onChange={onChange} error={errorOf('portals')} />}
                {value !== null && <Typography variant="caption" color="text.secondary">The Admin portal is always in it.</Typography>}
              </Stack>
            )} />
            <Controller control={form.control} name="offered" render={({ field: { value, onChange } }) => (
              <FormControlLabel sx={{ minHeight: 44 }} control={<Switch checked={value} onChange={(_, on) => onChange(on)} />} label="Organizations can choose it themselves" />
            )} />
            <FormError>{problem}</FormError>
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button onClick={onClose} disabled={busy}>Cancel</Button>
          <Button type="submit" variant="contained" disabled={busy}>{busy ? 'Saving…' : 'Save plan'}</Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}
