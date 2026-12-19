/** What counts: the leaderboards, the points of each action and what the places of a month or year bring. */
import { Card, Form, FormNumber, FormRows, FormSelect, FormSubmit, FormSwitch, FormText, notifySuccess, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { choices } from '../common.tsx';
import { newReward } from '../contests/api.ts';
import { planSchema } from '../contests/schemas.ts';
import { MONEY, PERIODS, savePlan, SOURCES, type Plan } from './api.ts';

const two = { display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr' } };
/** Numbers as the inputs hold them. */
const texts = <T extends object>(row: T) => Object.fromEntries(Object.entries(row).map(([k, v]) => [k, typeof v === 'number' ? String(v) : v]));

export function PlanForm({ plan, manager, onSaved }: Readonly<{ plan: Plan; manager: boolean; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(planSchema, {
    defaultValues: { boards: plan.boards.map(texts), rules: plan.rules.map(texts), rewards: plan.rewards.map(texts), lowest: String(plan.lowest) } as unknown as Record<string, unknown>,
    onSubmit: async (v) => {
      await savePlan(org.slug, v as unknown as Plan);
      notifySuccess('Saved. It counts from now on.');
      onSaved();
    },
  });
  const now = form.watch() as unknown as Plan;
  const kept = new Set(plan.boards.map((b) => b.id));
  const boards = now.boards.filter((b) => b.id).map((b) => ({ value: b.id, label: b.name || b.id }));
  if (!manager) {
    const on = plan.rules.filter((r) => r.on);
    return (
      <Card title="What counts">
        {on.length === 0 && <Typography variant="body2">Nothing counts by itself yet. An owner or admin switches it on.</Typography>}
        {on.map((r) => <Typography key={`${r.board}-${r.source}`} variant="body2">{r.name}: {r.points}{r.per > 0 && ` for every ${r.per}`}</Typography>)}
      </Card>
    );
  }
  return (
    <Form form={form} label="What counts" spacing={3}>
      <Card title="Leaderboards">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>One board for everybody, or several that count apart. On a public one people see the names others picked or their initials, never an address.</Typography>
        <FormRows name="boards" label="Leaderboard" newRow={() => ({ id: '', name: '', about: '', public: false, top: '20' })} min={1} max={10} addLabel="Add a leaderboard">
          {(nameOf, index) => (
            <Stack spacing={2}>
              <Box sx={two}>
                <FormText name={nameOf('name')} label="Name" />
                <FormText name={nameOf('id')} label="Short name in the address" hint="It cannot change later" disabled={kept.has(now.boards[index]!.id) && plan.boards[index]?.id === now.boards[index]!.id} />
                <FormText name={nameOf('about')} label="About" multiline />
                <FormNumber name={nameOf('top')} label="Places on the public page" hint="From 3 to 100" />
              </Box>
              <FormSwitch name={nameOf('public')} label="Anyone with the link sees it" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="Points for what people do">
        <Typography variant="body2" color="text.secondary" sx={{ mb: 1.5 }}>Each order, review or booking counts once. When it is cancelled or refunded its points are taken back.</Typography>
        <FormRows name="rules" label="Action" newRow={() => ({ name: '', source: 'orders', board: boards[0]?.value ?? '', points: '10', per: '0', most: '0', perDay: '0', on: true })} max={40} addLabel="Add an action">
          {(nameOf, index) => (
            <Stack spacing={2}>
              <Box sx={two}>
                <FormText name={nameOf('name')} label="Your word for it" hint="People read it in their history" />
                <FormSelect name={nameOf('source')} label="What happened" options={choices(SOURCES)} onChange={() => form.setValue(nameOf('per'), '0')} />
                <FormSelect name={nameOf('board')} label="Leaderboard" options={boards} />
                <FormNumber name={nameOf('points')} label="Points" />
                {MONEY.includes(now.rules[index]!.source) && <FormNumber name={nameOf('per')} label="For every full amount of" hint="0: once, whatever it cost" />}
                <FormNumber name={nameOf('most')} label="Most points for one" hint="0: no limit" />
                <FormNumber name={nameOf('perDay')} label="Times a day for one person" hint="0: no limit" />
              </Box>
              <FormSwitch name={nameOf('on')} label="It counts" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="Rewards for the top places">
        <FormRows name="rewards" label="Reward" newRow={() => ({ ...texts(newReward()), board: boards[0]?.value ?? '', period: 'month', on: true })} max={50} addLabel="Add a reward">
          {(nameOf) => (
            <Stack spacing={2}>
              <Box sx={two}>
                <FormSelect name={nameOf('board')} label="Leaderboard" options={boards} />
                <FormSelect name={nameOf('period')} label="How often" options={choices(PERIODS)} />
                <FormNumber name={nameOf('from')} label="From place" />
                <FormNumber name={nameOf('to')} label="To place" />
                <FormText name={nameOf('title')} label="Reward" />
                <FormText name={nameOf('about')} label="More about it" multiline />
              </Box>
              <FormSwitch name={nameOf('on')} label="It is given" />
            </Stack>
          )}
        </FormRows>
      </Card>
      <Card title="The least somebody can have">
        <FormNumber name="lowest" label="Lowest points" hint="0, or below it down to -100,000. Nobody falls under it, whatever is taken back" />
      </Card>
      <div><FormSubmit>Save</FormSubmit></div>
    </Form>
  );
}
