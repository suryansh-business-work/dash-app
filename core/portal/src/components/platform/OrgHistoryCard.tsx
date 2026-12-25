import { Alert, Box, Button, Card, CardContent, Skeleton, Stack, Typography } from '@mui/material';
import { useState } from 'react';
import type { OrgHistoryLine } from '../../../server/platform/orgHistory.ts';
import { useApi } from '../../api.ts';
import { formatDateTime } from '../../dates.tsx';

const FIRST = 8;

/** Who made and changed this organization, the newest first. For super-admins. */
export function OrgHistoryCard({ slug }: Readonly<{ slug: string }>) {
  const { data, error, reload } = useApi<OrgHistoryLine[]>(`/platform/orgs/${slug}/history`);
  const [all, setAll] = useState(false);
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3" sx={{ mb: 1 }}>History</Typography>
        {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
        {!data && !error && <Skeleton variant="rounded" height={120} />}
        {data?.length === 0 && <Typography variant="body2" color="text.secondary">Nothing was changed since the history is kept.</Typography>}
        <Stack component="ul" sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {data?.slice(0, all ? undefined : FIRST).map((line, i) => (
            <Box component="li" key={`${line.at}-${i}`} sx={{ py: 1.25, borderTop: i ? 1 : 0, borderColor: 'divider' }}>
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>{line.what}</Typography>
              <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{line.by}, {formatDateTime(line.at)}</Typography>
            </Box>
          ))}
        </Stack>
        {data && data.length > FIRST && !all && <Button onClick={() => setAll(true)}>Show all {data.length}</Button>}
      </CardContent>
    </Card>
  );
}
