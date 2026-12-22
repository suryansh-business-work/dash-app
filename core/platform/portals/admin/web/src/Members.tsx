/**
 * Members: everyone of the organization with their role, portals and details, what is missing about them, and the
 * changes of access that wait. Opening one shows the person's page (`/o/<org>/members/<email>`). Plain members see
 * who works here and can ask for portals.
 */
import { DataTable, EmailStatusBadge, EmailStatusProvider, SectionHeader, sectionPath, StatusChip, useApi, usePortal, type DataColumn } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { membersPath, type Person } from './api.ts';
import { Loading, Problem, useManager } from './common.tsx';
import { useEmailChecks } from './emailChecks.tsx';
import { AccessDialog, AskPortalsDialog } from './MemberDialogs.tsx';
import { MemberDetail } from './MemberDetail.tsx';
import { ACTION, issueText, nameOf, PersonChip, RoleChip, ROLE, STATUS, useOpens } from './people.tsx';

const ROLES = Object.entries(ROLE).map(([value, label]) => ({ value, label }));
const STATUSES = Object.entries(STATUS).map(([value, s]) => ({ value, label: s.label }));

export function Members({ title }: Readonly<{ title: string }>) {
  const email = useParams()['*'];
  return email ? <MemberDetail key={email} email={email} /> : <MemberList title={title} />;
}

function MemberList({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const go = useNavigate();
  const opens = useOpens();
  const people = useApi<{ items: Person[] }>(membersPath(org.slug));
  const [dialog, setDialog] = useState(false);
  const checks = useEmailChecks();

  const columns = useMemo<DataColumn<Person>[]>(() => {
    const everyone: DataColumn<Person>[] = [
      { field: 'name', header: 'Name', hideable: false, value: nameOf, render: (p) => <Typography variant="body2" sx={{ fontWeight: 600 }}>{nameOf(p)}</Typography> },
      { field: 'email', header: 'Email' },
      { field: 'role', header: 'Role', type: 'enum', options: ROLES, render: (p) => <RoleChip role={p.role} /> },
      { field: 'jobTitle', header: 'Job title' },
      { field: 'department.title', header: 'Department' },
      { field: 'location.title', header: 'Location', hidden: true },
    ];
    if (!manager) return everyone;
    const waiting = (p: Person) => (p.waiting ? ACTION[p.waiting.action] : '');
    return [
      ...everyone,
      { field: 'status', header: 'Status', type: 'enum', options: STATUSES, render: (p) => <PersonChip status={p.status} /> },
      { field: 'portals', header: 'Portals', value: (p) => opens(p.role, p.portals!) },
      { field: 'emailCheck', header: 'Email check', sortable: false, filterable: false, exportable: false, render: (p) => <EmailStatusBadge email={p.email} /> },
      { field: 'phone', header: 'Phone', hidden: true },
      { field: 'lastSeen', header: 'Last seen', type: 'datetime' },
      { field: 'issues', header: 'Needs attention', value: (p) => issueText(p.issues), render: (p) => <Typography variant="body2" color="error">{issueText(p.issues)}</Typography> },
      { field: 'waiting', header: 'Waiting', value: waiting, render: (p) => p.waiting && <StatusChip label={`${waiting(p)}: waiting`} tone="warn" /> },
    ];
  }, [manager, opens]);

  if (people.loading && !people.data) return <Loading />;
  if (people.error && !people.data) return <Problem error={people.error} retry={people.reload} />;
  const close = () => setDialog(false);
  const invited = () => {
    close();
    people.reload();
  };

  return (
    <EmailStatusProvider store={checks}>
      <Stack spacing={2}>
        <SectionHeader
          title={title}
          description={manager ? 'Everyone in the organization, what they open and what is missing about them. Open someone to change their access or details.' : 'Everyone in the organization. Open your own line to change your contact details.'}
          actions={<Button variant="contained" color="inherit" onClick={() => setDialog(true)}>{manager ? 'Invite' : 'Ask for portals'}</Button>}
        />
        <DataTable<Person>
          tableId={manager ? 'admin-members' : 'admin-members-short'}
          ariaLabel="Members"
          columns={columns}
          rows={people.data!.items}
          getRowId={(p) => p.email}
          rowLabel={nameOf}
          rowTone={(p) => (p.issues?.length ? 'bad' : undefined)}
          onRowClick={(p) => go(`${sectionPath(org.slug, 'members')}/${encodeURIComponent(p.email)}`)}
          searchPlaceholder="Search members"
          emptyText="No members yet."
        />
        {dialog && (manager ? <AccessDialog onClose={close} onDone={invited} /> : <AskPortalsDialog onClose={close} onDone={close} />)}
      </Stack>
    </EmailStatusProvider>
  );
}
