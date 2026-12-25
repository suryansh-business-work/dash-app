/** The menu: what is out today, what a dish costs to make, and what is left of its price. */
import { act, Card, formatMoney, Loaded, ModuleSection, Page, Rows, send, StatusChip, useApi, useDesk, usePortal, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Switch from '@mui/material/Switch';
import type { TeamDish } from './api.ts';
import { Choice } from './common.tsx';

/** Under a third of the price left is little for a kitchen. */
export function marginTone(percent: number): Tone {
  if (percent < 33) return 'bad';
  return percent < 60 ? 'warn' : 'good';
}

export function Menu({ title }: Readonly<{ title: string }>) {
  const { api, go, parts } = useDesk('menu');
  const { definition } = usePortal();
  const state = useApi<{ dishes: TeamDish[] }>(api('menu'));
  if (parts[0] === 'edit') {
    return <Page title="Dishes" actions={<Button color="inherit" onClick={() => { go(''); state.reload(); }}>Back to the menu</Button>}><ModuleSection module={definition.modules.find((m) => m.id === 'dishes')!} title="All dishes" /></Page>;
  }
  const offer = async (d: TeamDish) => { if (await act(() => send('POST', api(`menu/${d.id}`), { available: !d.available }), d.available ? 'Nobody can order it now.' : 'It is back on the menu.')) state.reload(); };
  return (
    <Page title={title} description="Turn off what is out; guests see it at once. Costs come from the recipes." actions={<Button variant="contained" onClick={() => go('/edit')}>Change the menu</Button>}>
      <Card>
        <Loaded state={state}>
          {({ dishes }) => (
            <Rows
              label="Menu" empty="No dishes yet." rows={dishes} id={(d) => d.id}
              columns={[
                { label: 'Dish', cell: (d) => d.name }, { label: 'Category', cell: (d) => <Choice module="dishes" field="category" value={d.category} /> }, { label: 'Price', cell: (d) => formatMoney(d.price), end: true },
                { label: 'Costs', cell: (d) => (d.cost === null ? 'No recipe' : formatMoney(d.cost)), end: true },
                { label: 'Left', cell: (d) => (d.marginPercent === null ? '' : <StatusChip label={`${d.marginPercent}%`} tone={marginTone(d.marginPercent)} />), end: true },
                { label: 'Available', cell: (d) => <Switch checked={d.available} onChange={() => void offer(d)} slotProps={{ input: { 'aria-label': `${d.name} is available` } }} />, end: true },
              ]}
            />
          )}
        </Loaded>
      </Card>
    </Page>
  );
}
