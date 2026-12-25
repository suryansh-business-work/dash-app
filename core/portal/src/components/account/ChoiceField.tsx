import { TextField } from '@mui/material';
import type { ComponentProps } from 'react';

export type Choice = { value: string | number; label: string };
type Props = Readonly<Omit<ComponentProps<typeof TextField>, 'select' | 'children'> & { choices: readonly Choice[] }>;

/** A long list to choose from: the browser's own, which phones show full screen and a keyboard searches by typing. */
export function ChoiceField({ choices, ...field }: Props) {
  return (
    <TextField {...field} select slotProps={{ select: { native: true }, inputLabel: { shrink: true } }}>
      {choices.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
    </TextField>
  );
}
