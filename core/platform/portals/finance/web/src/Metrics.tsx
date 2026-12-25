/**
 * The figures behind the Startup dashboard: what each one means and how it is worked out, and the organization's own
 * figures (a survey's score, the size of the waiting list), entered month by month in a form of real fields.
 */
import { Card, dates, DetailDrawer, formatMoney, FormDialog, FormNumber, FormSelect, FormText, PanelSection, useApi, useConfirm, usePortal, useSchemaForm, MoreFields, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { attempt, deltaText, Empty, Loaded, Tiles, useManager } from './common.tsx';
import { deleteFigure, metricsPath, saveFigure, type Meanings, type MetricUnit, type OwnFigure, type OwnInPeriod } from './desk.ts';
import { figureSchema } from './schemas.ts';

export const showUnit = (value: number, unit: MetricUnit): string => (unit === 'money' ? formatMoney(value) : unit === 'pct' ? `${value}%` : String(value));

/** The organization's own figures of the period, by the group they were given. */
export function OwnFigures({ rows }: Readonly<{ rows: readonly OwnInPeriod[] }>) {
  const groups = [...new Set(rows.map((r) => r.group))];
  return groups.map((group) => (
    <Card key={group} title={`${group}, entered by hand`}>
      <Tiles items={rows.filter((r) => r.group === group).map((r) => [r.label, r.metric ? showUnit(r.metric.value, r.unit) : '—', r.metric ? deltaText(r.metric.deltaPct ?? undefined) : 'No value for this period'])} />
    </Card>
  ));
}

function Meaning({ name, meaning, formula, now, children }: Readonly<{ name: string; meaning: string; formula: string; now?: string; children?: ReactNode }>) {
  return (
    <Box component="li" sx={{ py: 1 }}>
      <Stack direction="row" spacing={1} sx={{ justifyContent: 'space-between' }}>
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{name}</Typography>
        <Typography variant="body2">{now}</Typography>
      </Stack>
      {meaning && <Typography variant="body2">{meaning}</Typography>}
      {formula && <Typography variant="caption" color="text.secondary" component="p">{`Worked out: ${formula}`}</Typography>}
      {children}
    </Box>
  );
}

const list = { m: 0, p: 0, listStyle: 'none' };

/** `names`: the computed figures as the dashboard calls them, each with its value now. */
export function MetricsDrawer({ names, onClose, onChange }: Readonly<{ names: Record<string, { label: string; now: string }>; onClose: () => void; onChange: () => void }>) {
  const { org } = usePortal();
  const manager = useManager();
  const confirm = useConfirm();
  const figures = useApi<Meanings>(metricsPath(org.slug));
  const [editing, setEditing] = useState<OwnFigure | 'new' | null>(null);
  const changed = () => { figures.reload(); onChange(); };
  const remove = async (f: OwnFigure) => {
    if (await confirm({ title: `Delete ${f.label}?`, message: 'All its monthly values go with it.', confirmLabel: 'Delete', destructive: true })) await attempt(() => deleteFigure(org.slug, f.key), `${f.label} is deleted.`, changed);
  };
  return (
    <DetailDrawer open onClose={onClose} title="What the figures mean" footer={manager && <Button size="small" variant="contained" color="inherit" onClick={() => setEditing('new')}>Add a figure</Button>}>
      <Loaded from={figures}>
        {(d) => (
          <>
            <PanelSection title="Your own figures">
              {d.own.length === 0 ? <Empty>None yet. Add one that no record here holds, like a survey score.</Empty> : (
                <Box component="ul" sx={list}>
                  {d.own.map((f) => (
                    <Meaning key={f.key} name={f.label} meaning={f.meaning} formula={f.formula}>
                      <Typography variant="body2">{f.values.map((v) => `${dates.formatMonth(v.month)}: ${showUnit(v.value, f.unit)}`).join(' · ') || 'No value yet'}</Typography>
                      {manager && (
                        <Stack direction="row" spacing={1} sx={{ mt: 0.5 }}>
                          <Button size="small" aria-label={`Change ${f.label}`} onClick={() => setEditing(f)}>Change</Button>
                          <Button size="small" color="error" aria-label={`Delete ${f.label}`} onClick={() => void remove(f)}>Delete</Button>
                        </Stack>
                      )}
                    </Meaning>
                  ))}
                </Box>
              )}
            </PanelSection>
            <PanelSection title="Worked out from your records">
              <Box component="ul" sx={list}>
                {d.computed.map((c) => <Meaning key={c.key} name={names[c.key]?.label ?? c.label ?? c.key} now={names[c.key]?.now} meaning={c.meaning} formula={c.formula} />)}
              </Box>
            </PanelSection>
          </>
        )}
      </Loaded>
      {editing && <FigureDialog figure={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onDone={() => { setEditing(null); changed(); }} />}
    </DetailDrawer>
  );
}

const UNITS = [{ value: 'number', label: 'A number' }, { value: 'money', label: 'Money' }, { value: 'pct', label: 'A percentage' }];

function FigureDialog({ figure, onClose, onDone }: Readonly<{ figure: OwnFigure | null; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const valueIn = (month: string) => String(figure?.values.find((v) => v.month === month)?.value ?? '');
  const month = dates.monthOf(dates.todayKey());
  const form = useSchemaForm(figureSchema, {
    defaultValues: { label: figure?.label ?? '', unit: figure?.unit as string ?? 'number', group: figure?.group ?? '', meaning: figure?.meaning ?? '', formula: figure?.formula ?? '', month, value: valueIn(month) },
    onSubmit: async (values) => {
      await saveFigure(org.slug, { ...values, key: figure?.key ?? '', value: values.value ?? null });
      onDone();
    },
  });
  return (
    <FormDialog form={form} title={figure ? `Change ${figure.label}` : 'Add a figure'} onClose={onClose}>
      <FormText name="label" label="Name" />
      <FormSelect name="unit" label="It is" options={UNITS} />
      <FormText name="month" label="Month" type="month" slotProps={{ inputLabel: { shrink: true } }} onChange={(next) => form.setValue('value', valueIn(next))} />
      <FormNumber name="value" label="Value that month" hint="Empty takes the month's value away." />
      <MoreFields title={t('About the figure')}>
        <Stack spacing={2}>
          <FormText name="group" label="Group" hint="Where it stands on the dashboard, like Marketing or Product." />
          <FormText name="meaning" label="What it tells" multiline minRows={2} />
          <FormText name="formula" label="How it is worked out" />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}
