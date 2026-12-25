/** Every bot of the organization: what it did, what keeps it from going live, copies and deletes, and the way into the builder. */
import {
  type DataColumn, DataTable, errorMessage, FormDialog, FormText, Loading, notifyError, notifySuccess, Problem, rules, SectionHeader, StatusChip, useApi, useConfirm, usePortal,
  useSchemaForm, y,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { createBot, deleteBot, duplicateBot, paths, type Bot, type BusinessNumber } from './api.ts';
import { BotSwitch } from './BotSwitch.tsx';
import { BotBuilder } from './Builder.tsx';
import { BotChip, numberName, NumbersInput, str, tags, useIsAdmin, wordsRule } from './common.tsx';
import { StartDialog } from './StartDialog.tsx';

const BOT = y.object({ name: rules.text(200).required('Name the bot.'), description: rules.text(10_000), numbers: wordsRule });

function NewBotDialog({ numbers, onDone, onClose }: Readonly<{ numbers: BusinessNumber[]; onDone: (id: string) => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(BOT, {
    defaultValues: { name: '', description: '', numbers: numbers.length === 1 ? [str(numbers[0]!.values.number)] : [] },
    onSubmit: async (values) => onDone((await createBot(org.slug, values)).id),
  });
  return (
    <FormDialog
      title="New bot" submitLabel="Create" onClose={onClose} form={form}
      description="It starts as a draft with a small conversation you can change. It answers nobody until you switch it on."
    >
      <FormText name="name" label="Name" required />
      <FormText name="description" label="What it is for" multiline minRows={2} />
      <NumbersInput name="numbers" label="Answers on" all={numbers} help="You can choose the numbers later too." />
    </FormDialog>
  );
}

function BotList({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const admin = useIsAdmin();
  const confirm = useConfirm();
  const { data, error, reload } = useApi<{ items: Bot[] }>(paths.bots(org.slug));
  const numbers = useApi<{ items: BusinessNumber[] }>(paths.numbers(org.slug)).data?.items ?? [];
  const [creating, setCreating] = useState(false);
  const [starting, setStarting] = useState<Bot | null>(null);

  const act = async (what: () => Promise<unknown>, done: string) => {
    try {
      await what();
      notifySuccess(done);
      reload();
    } catch (err) {
      notifyError(errorMessage(err));
    }
  };
  const remove = async (b: Bot) => {
    const sure = await confirm({ title: `Delete ${str(b.values.name)}?`, message: 'It stops answering and its runs end. What it did stays in the history.', confirmLabel: 'Delete', destructive: true });
    if (sure) await act(() => deleteBot(org.slug, b.id), 'The bot is deleted.');
  };

  const columns: DataColumn<Bot>[] = [
    {
      field: 'values.name', header: 'Bot', hideable: false, minWidth: 180,
      render: (b) => (
        <>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(b.values.name)}</Typography>
          {str(b.values.description) && <Typography variant="caption" color="text.secondary">{str(b.values.description)}</Typography>}
        </>
      ),
    },
    {
      field: 'values.status', header: 'Status', type: 'enum', options: [{ value: 'draft', label: 'Draft' }, { value: 'live', label: 'Live' }, { value: 'paused', label: 'Paused' }],
      render: (b) => (
        <Stack direction="row" sx={{ gap: 0.5 }}>
          <BotChip status={str(b.values.status)} />
          {b.values.testMode === true && <StatusChip label="Test" tone="info" />}
          {str(b.values.draftAt) && <StatusChip label="Changes not published" tone="warn" />}
        </Stack>
      ),
    },
    { field: 'published.version', header: 'Version', type: 'number', align: 'right' },
    { field: 'numbers', header: 'Numbers', value: (b) => tags(b.values.numbers).map((n) => numberName(n, numbers)).join(', ') },
    { field: 'keywords', header: 'Trigger words', value: (b) => tags(b.values.keywords).join(', ') },
    { field: 'issues', header: 'Problems', type: 'number', align: 'right' },
    { field: 'stats.runs', header: 'Runs', type: 'number', align: 'right' },
    { field: 'stats.active', header: 'Going on', type: 'number', align: 'right' },
    { field: 'stats.failed', header: 'Failed', type: 'number', align: 'right', hidden: true },
    { field: 'stats.lastAt', header: 'Last run', type: 'datetime' },
    {
      field: 'actions', header: 'Actions', type: 'actions',
      render: (b) => (
        <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
          {b.values.status === 'live' && <Button size="small" color="inherit" onClick={() => setStarting(b)}>Start for a contact</Button>}
          {admin && <BotSwitch bot={{ id: b.id, name: str(b.values.name), status: str(b.values.status) }} onDone={reload} />}
          {admin && <Button size="small" color="inherit" onClick={() => void act(() => duplicateBot(org.slug, b.id), 'A copy is made as a draft.')}>Duplicate</Button>}
          {admin && <Button size="small" color="error" onClick={() => void remove(b)}>Delete</Button>}
        </Stack>
      ),
    },
  ];

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Chat bots that answer customers on WhatsApp: draw the conversation, test it, then switch it on."
        actions={admin && <Button size="small" variant="contained" onClick={() => setCreating(true)}>New bot</Button>}
      />
      {error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
        <DataTable<Bot>
          tableId="agents.bots" ariaLabel="Bots" columns={columns} rows={data.items} getRowId={(b) => b.id} rowLabel={(b) => str(b.values.name)}
          onRowClick={(b) => onOpen(b.id)} emptyText="No bots yet. Make one to answer customers by itself."
        />
      )}
      {creating && <NewBotDialog numbers={numbers} onClose={() => setCreating(false)} onDone={onOpen} />}
      {starting && <StartDialog bot={starting} onClose={() => setStarting(null)} />}
    </Stack>
  );
}

/** The list, or the builder of the bot in the address (`?bot=`). */
export function Bots({ title }: Readonly<{ title: string }>) {
  const [params, setParams] = useSearchParams();
  const open = params.get('bot');
  if (open) return <BotBuilder key={open} id={open} onBack={() => setParams({})} />;
  return <BotList title={title} onOpen={(id) => setParams({ bot: id })} />;
}
