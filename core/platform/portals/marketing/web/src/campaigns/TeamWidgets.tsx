/** Two cards of the campaign dashboard with figures of their own: who has how much to do, and the busiest links. */
import { numberText, ScrollBox, sectionPath, staffPath, useApi, usePortal, withQuery, type StaffMember } from '@dashapp/platform-ui';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { insightsPath, type Dashboard } from '../api.ts';
import { Empty, Loading, Problem } from '../common.tsx';
import { workloadPath, type Load } from '../winbackApi.ts';

export function Workload() {
  const { org } = usePortal();
  const load = useApi<{ people: Load[] }>(workloadPath(org.slug));
  const people = load.data?.people ?? [];
  const emails = people.map((p) => p.email).filter(Boolean).slice(0, 100);
  const staff = useApi<{ items: StaffMember[] }>(emails.length > 0 ? withQuery(staffPath(org.slug), new URLSearchParams({ emails: emails.join(',') }).toString()) : null);
  const name = (email: string) => (email ? staff.data?.items.find((s) => s.email.toLowerCase() === email)?.name ?? email : 'Nobody yet');
  if (load.error) return <Problem error={load.error} retry={load.reload} />;
  if (!load.data) return <Loading />;
  if (people.length === 0) return <Empty>Nobody has anything to do. Open tasks, approvals, comments, chats and follow-ups show up here.</Empty>;
  return (
    <ScrollBox label="Team workload">
      <Table size="small" aria-label="Team workload">
        <TableHead>
          <TableRow>
            <TableCell>Who</TableCell>
            {['Tasks', 'Approvals', 'Comments', 'Chats', 'Follow-ups', 'All'].map((h) => <TableCell key={h} align="right">{h}</TableCell>)}
          </TableRow>
        </TableHead>
        <TableBody>
          {people.map((p) => (
            <TableRow key={p.email}>
              <TableCell component="th" scope="row">{name(p.email)}</TableCell>
              <TableCell align="right">{numberText(p.tasks)}{p.overdue > 0 && <Typography variant="body2" component="span" color="error"> ({numberText(p.overdue)} late)</Typography>}</TableCell>
              {[p.approvals, p.comments, p.chats, p.followUps, p.all].map((n, i) => <TableCell key={i} align="right">{numberText(n)}</TableCell>)}
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </ScrollBox>
  );
}

export function TopLinks() {
  const { org } = usePortal();
  const found = useApi<Dashboard>(insightsPath(org.slug));
  if (found.error) return <Problem error={found.error} retry={found.reload} />;
  if (!found.data) return <Loading />;
  const { links } = found.data;
  if (links.length === 0) return <Empty>No short link was opened in the last 30 days.</Empty>;
  return (
    <Stack spacing={1}>
      <Table size="small" aria-label="Most clicked links">
        <TableBody>
          {links.map((l) => <TableRow key={l.id}><TableCell>{l.label ?? 'Untitled link'}</TableCell><TableCell align="right">{numberText(l.clicks)}</TableCell></TableRow>)}
        </TableBody>
      </Table>
      <Typography variant="body2">In the last 30 days. <Link href={sectionPath(org.slug, 'links')}>All links</Link></Typography>
    </Stack>
  );
}
