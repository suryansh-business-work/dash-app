/** Read-only people: a member who may see every page and figure of Finance and change nothing, like an analyst or an auditor. */
import { Card, formatDateTime, notifySuccess, SectionHeader, StatusChip, useApi, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { Loaded, Rows, useManager, type Cell } from './common.tsx';
import { NoteDialog } from './Dialogs.tsx';
import { accessPath, saveAccess, type Access as Answer, type Person } from './desk.ts';

const ROLES: Record<string, string> = { owner: 'Owner', admin: 'Admin', member: 'Member' };
const COLUMNS: Array<Cell<Person>> = [
  { label: 'Person', value: (p) => p.email },
  { label: 'Role', value: (p) => ROLES[p.role] ?? p.role },
  { label: 'In Finance', value: (p) => <StatusChip label={p.readOnly ? 'Reads only' : 'Reads and writes'} tone={p.readOnly ? 'info' : 'neutral'} /> },
  { label: 'Set by', value: (p) => (p.by ? `${p.by}, ${formatDateTime(p.at!)}` : '—') },
];

export function Access({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const access = useApi<Answer>(accessPath(org.slug));
  const [changing, setChanging] = useState<Person | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Members who see all of Finance and change nothing. Owners and admins keep their rights." />
      <Loaded from={access}>
        {(d) => (
          <>
            <Card title="People with Finance">
              <Rows label="People with Finance" rows={d.people} columns={COLUMNS} keyOf={(p) => p.email} empty="Nobody has this portal yet."
                action={(p) => manager && p.role === 'member' && <Button size="small" aria-label={`Change ${p.email}`} onClick={() => setChanging(p)}>Change</Button>} />
            </Card>
          </>
        )}
      </Loaded>
      {changing && <AccessDialog person={changing} onClose={() => setChanging(null)} onDone={() => { setChanging(null); notifySuccess('Saved.'); access.reload(); }} />}
    </Stack>
  );
}

function AccessDialog({ person, onClose, onDone }: Readonly<{ person: Person; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const what = person.readOnly ? 'Let them write again' : 'Make them read-only';
  return (
    <NoteDialog
      title={`${what}: ${person.email}`} submitLabel={what} onClose={onClose} label="Reason" missing="Say why." hint="It is kept in the change history."
      description={person.readOnly ? 'They can enter and change what every member can.' : 'They see every page and figure. Every change they try is refused, here and through their own tools.'}
      save={async (note) => {
        await saveAccess(org.slug, { email: person.email, readOnly: !person.readOnly, note });
        onDone();
      }}
    />
  );
}
