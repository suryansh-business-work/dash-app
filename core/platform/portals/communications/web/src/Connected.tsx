/** Which connection each channel goes out through and what is wrong with it, with the way to set it up. */
import { Card, errorMessage, orgApi, StatusChip, useApi, usePortal, type Tone } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';

type State = 'working' | 'attention' | 'off' | 'none';
export type Channel = { slot: string; name: string; state: State; message: string; choices?: Array<{ id: string; name: string; provider: string | null; isDefault: boolean }> };

const SHOWN: Record<State, { label: string; tone: Tone }> = {
  working: { label: 'Working', tone: 'good' },
  attention: { label: 'Needs attention', tone: 'bad' },
  off: { label: 'Off', tone: 'warn' },
  none: { label: 'Not connected', tone: 'neutral' },
};

export const useConnections = (org: string) => useApi<{ items: Channel[]; setup: string; away?: boolean }>(`${orgApi(org)}/channel-connections`);

export function Connected() {
  const { org } = usePortal();
  const { data, error } = useConnections(org.slug);
  // The dashboard stands without it: Integrations may be away for a moment.
  if (error) return <Typography variant="caption" color="text.secondary">The state of the connections could not be read: {errorMessage(error)}</Typography>;
  if (!data) return null;
  if (data.away) return <Typography variant="caption" color="text.secondary">Integrations does not answer just now, so the state of the connections is not shown.</Typography>;
  return (
    <Card title="Connections" action={<Button size="small" href={data.setup}>Set up in Integrations</Button>}>
      <Box component="ul" aria-label="Connections" sx={{ listStyle: 'none', m: 0, p: 0, display: 'grid', gap: 1.5, gridTemplateColumns: 'repeat(auto-fit, minmax(min(180px, 100%), 1fr))' }}>
        {data.items.map((c) => (
          <Box component="li" key={c.slot}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{c.name} <StatusChip {...SHOWN[c.state]} /></Typography>
            <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{c.message}</Typography>
          </Box>
        ))}
      </Box>
    </Card>
  );
}
