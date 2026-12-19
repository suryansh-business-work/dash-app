import ArrowDownward from '@mui/icons-material/ArrowDownward';
import ArrowUpward from '@mui/icons-material/ArrowUpward';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useId, useState } from 'react';
import { errorMessage } from '../api.ts';
import type { SavedLayout } from '../engine/layouts.ts';
import { notifyError } from '../feedback/notify.tsx';
import { t } from '../i18n/texts.ts';

/** How one person wants the overview: the ids in their order, and the ones they do not want to see. */
export type Arrangement = { order: string[]; hidden: string[] };
const isTexts = (value: unknown) => Array.isArray(value) && value.every((one) => typeof one === 'string');
export const isArrangement = (value: unknown): value is Arrangement =>
  typeof value === 'object' && value !== null && isTexts((value as Arrangement).order) && isTexts((value as Arrangement).hidden);

/** The parts in the person's order; parts that are new since then come last. */
export function inOrder<T extends { id: string }>(parts: readonly T[], saved: Arrangement | null): T[] {
  const place = (part: T) => {
    const at = saved?.order.indexOf(part.id) ?? -1;
    return at < 0 ? Number.MAX_SAFE_INTEGER : at;
  };
  return [...parts].sort((a, b) => Math.sign(place(a) - place(b)));
}
/** The same, without the parts they left out. */
export const arranged = <T extends { id: string }>(parts: readonly T[], saved: Arrangement | null): T[] => inOrder(parts, saved).filter((part) => !saved?.hidden.includes(part.id));

type Part = { id: string; label: string };

function Parts({ title, parts, hidden, onMove, onShow }: Readonly<{
  title: string; parts: Part[]; hidden: ReadonlySet<string>; onMove: (from: number, by: number) => void; onShow: (id: string, show: boolean) => void;
}>) {
  const heading = useId();
  return (
    <Stack spacing={0.5}>
      <Typography id={heading} variant="h3">{title}</Typography>
      <Stack component="ul" aria-labelledby={heading} sx={{ listStyle: 'none', p: 0, m: 0 }}>
        {parts.map(({ id, label }, index) => (
          <Stack key={id} component="li" direction="row" sx={{ alignItems: 'center' }}>
            <FormControlLabel sx={{ flexGrow: 1, minWidth: 0 }} label={label} control={<Checkbox checked={!hidden.has(id)} onChange={(event) => onShow(id, event.target.checked)} />} />
            <IconButton aria-label={t('Move {{widget}} up', { widget: label })} disabled={index === 0} onClick={() => onMove(index, -1)}><ArrowUpward fontSize="small" /></IconButton>
            <IconButton aria-label={t('Move {{widget}} down', { widget: label })} disabled={index === parts.length - 1} onClick={() => onMove(index, 1)}><ArrowDownward fontSize="small" /></IconButton>
          </Stack>
        ))}
      </Stack>
    </Stack>
  );
}

/** Which numbers and charts of the overview a person sees, and in which order. Only for themselves. */
export function ArrangeOverview({ kpis, charts, layout, onClose }: Readonly<{ kpis: readonly Part[]; charts: readonly Part[]; layout: SavedLayout<Arrangement>; onClose: () => void }>) {
  const heading = useId();
  const [groups, setGroups] = useState(() => [inOrder(kpis, layout.value), inOrder(charts, layout.value)]);
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set(layout.value?.hidden));
  const [busy, setBusy] = useState(false);

  const move = (group: number) => (from: number, by: number) => setGroups((all) => all.map((parts, index) => {
    if (index !== group) return parts;
    const next = [...parts];
    next.splice(from + by, 0, ...next.splice(from, 1));
    return next;
  }));
  const show = (id: string, on: boolean) => setHidden((now) => new Set(on ? [...now].filter((one) => one !== id) : [...now, id]));
  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    try {
      await work();
      onClose();
    } catch (failed) {
      notifyError(t('Could not save the layout: {{message}}', { message: errorMessage(failed) }));
      setBusy(false);
    }
  };
  const save = () => run(() => layout.save({ order: groups.flat().map((part) => part.id), hidden: [...hidden] }));
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" aria-labelledby={heading}>
      <DialogTitle id={heading}>{t('Arrange the overview')}</DialogTitle>
      <DialogContent>
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">{t('Choose what you see here and in which order. It changes only for you.')}</Typography>
          {[t('Numbers'), t('Charts')].map((title, group) => groups[group]!.length > 0 && (
            <Parts key={title} title={title} parts={groups[group]!} hidden={hidden} onMove={move(group)} onShow={show} />
          ))}
        </Stack>
      </DialogContent>
      <DialogActions>
        {layout.value && <Button color="inherit" disabled={busy} onClick={() => void run(layout.reset)} sx={{ mr: 'auto' }}>{t('Reset')}</Button>}
        <Button color="inherit" onClick={onClose}>{t('Cancel')}</Button>
        <Button variant="contained" disabled={busy} onClick={() => void save()}>{t('Save')}</Button>
      </DialogActions>
    </Dialog>
  );
}
