/** What the team does for one customer: a note, points, a reward, feedback they gave, and joining two records of one person. */
import { act, FormDialog, FormNumber, FormRecordInput, FormSelect, FormText, rules, send, useConfirm, useDesk, useRecords, useSchemaForm, y, type AnySchema } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState, type ReactNode } from 'react';
import { CUSTOMER } from './common.tsx';

type Work = 'notes' | 'points' | 'rewards' | 'feedback';

export const words = (most: number) => y.string().trim().max(most, `Use up to ${most} letters.`);
export const schemas = {
  notes: y.object({ text: words(2000).required('Write the note.') }),
  points: y.object({
    points: rules.whole(-1_000_000, 1_000_000, 'Enter the points to give or take.').required('Enter the points to give or take.').notOneOf([0], 'Enter the points to give or take.'),
    reason: words(200).required('Say why.'),
  }),
  rewards: y.object({ reward: y.string().required('Choose the reward.') }),
  feedback: y.object({ rating: rules.whole(1, 5, 'Choose 1 to 5.').required('Choose 1 to 5.'), comment: words(2000).default(''), about: words(200).default('') }),
};
export const joinSchema = y.object({ customer: y.string().required('Find the other record.') });

const START = { notes: { text: '' }, points: { points: '', reason: '' }, rewards: { reward: '' }, feedback: { rating: '5', comment: '', about: '' } };
const NAMES = { notes: 'Write a note', points: 'Give or take points', rewards: 'Give a reward', feedback: 'Write down feedback' };
const DONE = { notes: 'Note saved.', points: 'Points changed.', rewards: 'Voucher made. The customer gets its code.', feedback: 'Feedback saved.' };
export const RATINGS = ['5', '4', '3', '2', '1'].map((value) => ({ value, label: `${value} of 5` }));

type Props = Readonly<{ id: string; onDone: () => void; onClose: () => void }>;

function WorkDialog({ id, work, onDone, onClose, children }: Props & { work: Work; children: ReactNode }) {
  const { api } = useDesk('customers');
  const form = useSchemaForm(schemas[work] as AnySchema, {
    defaultValues: START[work],
    onSubmit: async (v) => {
      if (!await act(() => send('POST', api(`people/${id}/${work}`), v), DONE[work])) return;
      onDone();
      onClose();
    },
  });
  return <FormDialog title={NAMES[work]} form={form} onClose={onClose}>{children}</FormDialog>;
}

function Rewards({ points }: Readonly<{ points: number }>) {
  const offered = useRecords('rewards').items.filter((r) => r.values.active !== false);
  const options = offered.map((r) => ({ value: r.id, label: `${String(r.values.name)} (${String(r.values.points)} points)`, disabled: Number(r.values.points) > points }));
  return <FormSelect name="reward" label="Reward" required options={options} hint={`This customer has ${points} points.`} />;
}

function Join({ id, name, onDone, onClose }: Props & { name: string }) {
  const { api } = useDesk('customers');
  const confirm = useConfirm();
  const form = useSchemaForm(joinSchema, {
    defaultValues: { customer: '' },
    onSubmit: async ({ customer }) => {
      const sure = await confirm({ title: 'Join these records?', message: `Everything of the other record goes to ${name}, and the other record ends.`, confirmLabel: 'Join', destructive: true });
      if (!sure || !await act(() => send('POST', api(`people/${id}/merge`), { from: customer }), 'Joined.')) return;
      onDone();
      onClose();
    },
  });
  return (
    <FormDialog title={`Another record of ${name}`} description="For one person who is here twice." submitLabel="Join" form={form} onClose={onClose}>
      <FormRecordInput field={{ ...CUSTOMER, label: 'The other record' }} name="customer" />
    </FormDialog>
  );
}

export function CustomerActions({ id, name, points, onDone }: Readonly<{ id: string; name: string; points: number; onDone: () => void }>) {
  const { boss } = useDesk('customers');
  const [open, setOpen] = useState<Work | 'join' | null>(null);
  const FIELDS = {
    notes: <FormText name="text" label="Note" required multiline minRows={3} />,
    points: <><FormNumber name="points" label="Points" required hint="Below zero takes points." /><FormText name="reason" label="Why" required hint="The customer sees this." /></>,
    rewards: <Rewards points={points} />,
    feedback: <><FormSelect name="rating" label="Rating" required options={RATINGS} /><FormText name="comment" label="What they said" multiline minRows={3} /><FormText name="about" label="About" hint="An order number, a visit." /></>,
  };
  const props = { id, onDone, onClose: () => setOpen(null) };
  const offered = (Object.keys(FIELDS) as Work[]).filter((w) => w !== 'points' || boss);
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
      {offered.map((w) => <Button key={w} size="small" variant="outlined" onClick={() => setOpen(w)}>{NAMES[w]}</Button>)}
      {boss && <Button size="small" onClick={() => setOpen('join')}>Join a double record</Button>}
      {open === 'join' && <Join {...props} name={name} />}
      {open && open !== 'join' && <WorkDialog key={open} {...props} work={open}>{FIELDS[open]}</WorkDialog>}
    </Stack>
  );
}
