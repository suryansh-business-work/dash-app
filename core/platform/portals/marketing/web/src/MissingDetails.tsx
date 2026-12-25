/** Email addresses, phone numbers and handles contacts lack, found in other records of the same person. */
import { Card, notifySuccess, notifyWarning, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { plural, useRun } from './common.tsx';
import { decideMissing, missingPath, type MissingDetail } from './foundApi.ts';

const FIELDS = { email: 'Email', phone: 'Phone', handle: 'Handle' };
const FROM: Record<string, string> = { customer: 'a customer of another portal', website: 'a form on your website', chat: 'a direct message', found: 'the found contacts' };

/** Shows nothing while nothing is missing or while it cannot load: the list below matters more. */
export function MissingDetails() {
  const { org } = usePortal();
  const list = useApi<{ total: number; items: MissingDetail[] }>(missingPath(org.slug));
  const [busy, run] = useRun();
  if (!list.data || list.data.total === 0) return null;
  const { total, items } = list.data;
  const decide = async (what: MissingDetail[], action: 'take' | 'leave') => {
    const done = await run(async () => {
      const a = await decideMissing(org.slug, what, action);
      const said = `${plural(a.done, 'detail', 'details')} ${action === 'take' ? 'filled in' : 'left out'}.`;
      if (a.failed.length > 0) notifyWarning(`${said} ${a.failed.join(' ')}`);
      else notifySuccess(said);
    });
    if (done) list.reload();
  };
  return (
    <Card title={`Missing details found (${total})`}>
      <Stack spacing={1.5}>
        <Typography variant="body2">These contacts lack a detail that another record of the same person has. Fill it in and campaigns reach them there too; an earlier no still counts.</Typography>
        <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', maxHeight: 360, overflowY: 'auto' }}>
          {items.map((m) => {
            const what = `${FIELDS[m.field]} ${m.value} for ${m.name}`;
            return (
              <Box key={`${m.contact} ${m.field} ${m.value}`} component="li" sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center', borderTop: 1, borderColor: 'divider', py: 1 }}>
                <Box sx={{ flex: 1, minWidth: 200 }}>
                  <Typography variant="body1" sx={{ overflowWrap: 'anywhere' }}>{m.name}: {m.value}</Typography>
                  <Typography variant="caption" color="text.secondary">{FIELDS[m.field]} from {FROM[m.from] ?? m.from}</Typography>
                </Box>
                <Button size="small" disabled={busy} aria-label={`Use ${what}`} onClick={() => void decide([m], 'take')}>Use it</Button>
                <Button size="small" color="inherit" disabled={busy} aria-label={`Leave out ${what}`} onClick={() => void decide([m], 'leave')}>Leave out</Button>
              </Box>
            );
          })}
        </Box>
        <div><Button variant="outlined" disabled={busy} onClick={() => void decide(items, 'take')}>Use all shown</Button></div>
      </Stack>
    </Card>
  );
}
