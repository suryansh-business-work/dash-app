/** Materials at a site: ordered, received, used and returned, from the purchase documents. */
import { useApi } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import type { Stock as Facts } from './api.ts';
import { Loaded, Page, useDesk, useProject } from './common.tsx';

const n = (x: number) => x.toLocaleString();

function Materials({ d }: Readonly<{ d: Facts }>) {
  if (d.rows.length === 0) return <Typography color="text.secondary">Nothing ordered for {d.project.name} yet.</Typography>;
  return (
    <Table size="small" aria-label="Stock">
      <TableHead>
        <TableRow>{['Material', 'Ordered', 'Received', 'Used', 'Returned', 'In stock', 'Still to come'].map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow>
      </TableHead>
      <TableBody>
        {d.rows.map((r) => (
          <TableRow key={r.material}>
            <TableCell>{r.material}{r.measure && ` (${r.measure})`}</TableCell>
            <TableCell>{n(r.ordered)}</TableCell><TableCell>{n(r.received)}</TableCell><TableCell>{n(r.issued)}</TableCell><TableCell>{n(r.returned)}</TableCell>
            <TableCell sx={{ fontWeight: 700, color: r.inStock <= 0 ? 'error.main' : undefined }}>{n(r.inStock)}</TableCell><TableCell>{n(r.waiting)}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

export function Stock({ title }: Readonly<{ title: string }>) {
  const desk = useDesk('stock');
  const { project, picker } = useProject('stock');
  const state = useApi<Facts>(project ? desk.api('stock', { project }) : null);
  return (
    <Page title={title} description="Write orders, goods received, issues to work and returns under Purchases; the stock follows." actions={<Stack direction="row" sx={{ gap: 1 }}>{picker}<Button onClick={() => desk.open('purchases')}>Purchases</Button></Stack>}>
      {project ? <Loaded state={state}>{(d) => <Materials d={d} />}</Loaded> : <Typography color="text.secondary">Add a project first.</Typography>}
    </Page>
  );
}
