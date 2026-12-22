import GridView from '@mui/icons-material/GridViewOutlined';
import Search from '@mui/icons-material/Search';
import ViewList from '@mui/icons-material/ViewListOutlined';
import {
  Alert, Box, Button, Card, CardActionArea, InputAdornment, Skeleton, Stack, TextField, ToggleButton, ToggleButtonGroup, Typography,
} from '@mui/material';
import { useState } from 'react';
import { useApi } from '../api.ts';
import { Page } from '../components/Page.tsx';
import { AppIcon } from '../components/platform/appIcons.tsx';
import type { Catalog } from '../components/platform/shared.tsx';
import { monoFont } from '../theme.ts';

type View = 'grid' | 'list';
type Item = { id: string; icon: string; name: string; summary: string; host: string; url: string };
const VIEW_KEY = 'portal-apps-view';

function Host({ host }: Readonly<{ host: string }>) {
  return <Typography variant="caption" color="text.secondary" sx={{ fontFamily: monoFont, fontSize: 13, overflowWrap: 'anywhere' }}>{host}</Typography>;
}

/** One app as a card that opens the portal in a new tab. */
function AppCard({ item }: Readonly<{ item: Item }>) {
  return (
    <Card variant="outlined" sx={{ height: '100%' }}>
      <CardActionArea href={item.url} target="_blank" rel="noopener" aria-label={`Open ${item.name} (${item.host})`} sx={{ height: '100%', p: 1.75, display: 'flex', alignItems: 'flex-start', gap: 1.75 }}>
        <AppIcon icon={item.icon} size={52} />
        <Stack spacing={0.5} sx={{ minWidth: 0, flexGrow: 1, height: '100%' }}>
          <Typography variant="body2" sx={{ fontWeight: 700 }}>{item.name}</Typography>
          <Typography variant="body2" color="text.secondary" sx={{ fontSize: 14, lineHeight: 1.45, display: '-webkit-box', WebkitLineClamp: 3, WebkitBoxOrient: 'vertical', overflow: 'hidden' }}>
            {item.summary}
          </Typography>
          <Box sx={{ flexGrow: 1 }} />
          <Host host={item.host} />
        </Stack>
      </CardActionArea>
    </Card>
  );
}

/** One app as a row of the list view. */
function AppRow({ item }: Readonly<{ item: Item }>) {
  return (
    <CardActionArea href={item.url} target="_blank" rel="noopener" aria-label={`Open ${item.name} (${item.host})`}
      sx={{ px: 1.75, py: 1.25, display: 'flex', alignItems: 'center', gap: 1.5, '& + &': { borderTop: 1, borderColor: 'divider' } }}>
      <AppIcon icon={item.icon} size={40} />
      <Box sx={{ minWidth: 0, flexGrow: 1 }}>
        <Typography variant="body2" sx={{ fontWeight: 700 }}>{item.name}</Typography>
        <Typography variant="body2" color="text.secondary" noWrap sx={{ fontSize: 14 }}>{item.summary}</Typography>
      </Box>
      <Box sx={{ display: { xs: 'none', sm: 'block' }, flexShrink: 0 }}><Host host={item.host} /></Box>
    </CardActionArea>
  );
}

/** A group: overline with its count, a rule, its use case on the right, then its apps. */
function Group({ name, summary, items, view }: Readonly<{ name: string; summary: string; items: Item[]; view: View }>) {
  return (
    <Box component="section" aria-label={name}>
      <Stack direction="row" spacing={1.5} sx={{ alignItems: 'center', mb: 1.25 }}>
        <Typography variant="overline" sx={{ fontWeight: 700, letterSpacing: '0.08em', lineHeight: 1.5, flexShrink: 0 }}>
          {name} <Box component="span" sx={{ color: 'text.secondary', fontWeight: 500, ml: 0.75 }}>{items.length}</Box>
        </Typography>
        <Box sx={{ flexGrow: 1, borderTop: 1, borderColor: 'divider' }} />
        <Typography variant="caption" color="text.secondary" sx={{ flexShrink: 0, display: { xs: 'none', sm: 'block' } }}>{summary}</Typography>
      </Stack>
      {view === 'grid' ? (
        <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', sm: 'repeat(2, minmax(0, 1fr))', lg: 'repeat(3, minmax(0, 1fr))' } }}>
          {items.map((item) => <AppCard key={item.id} item={item} />)}
        </Box>
      ) : (
        <Card variant="outlined">{items.map((item) => <AppRow key={item.id} item={item} />)}</Card>
      )}
    </Box>
  );
}

/** Every app of the platform, grouped, as cards or a list, with search. Each organization opens the portals at its own address. */
export function AppsPage() {
  const { data, error, reload } = useApi<Catalog>('/platform/catalog');
  const [query, setQuery] = useState('');
  const [view, setView] = useState<View>(() => (localStorage.getItem(VIEW_KEY) === 'list' ? 'list' : 'grid'));

  const changeView = (next: View | null) => {
    if (!next) return;
    localStorage.setItem(VIEW_KEY, next);
    setView(next);
  };

  const needle = query.trim().toLowerCase();
  const matches = (item: Item) => !needle || `${item.name} ${item.summary} ${item.host}`.toLowerCase().includes(needle);
  const groups = data
    ? [
      {
        id: 'superadmin', name: 'Platform', summary: 'Organizations, people and their portal access.',
        items: [{ id: 'superadmin', icon: 'superadmin', name: data.superadmin.name, summary: data.superadmin.summary, host: data.superadmin.host, url: `https://${data.superadmin.host}` }],
      },
      ...data.groups.map((group) => ({
        id: group.id, name: group.name, summary: group.summary,
        items: data.apps.filter((app) => app.group === group.id).map((app) => ({ id: app.id, icon: app.icon, name: app.name, summary: app.summary, host: `${app.id}.${data.domain}`, url: app.url })),
      })),
    ].map((group) => ({ ...group, items: group.items.filter(matches) })).filter((group) => group.items.length > 0)
    : [];

  return (
    <Page
      title="Apps" description="Every app on the platform and what it is for. Each organization opens the portals at its own address."
      actions={<>
        <TextField placeholder="Search apps" value={query} onChange={(event) => setQuery(event.target.value)} sx={{ width: { xs: 'auto', sm: 240 }, flexGrow: 1 }}
          slotProps={{ htmlInput: { 'aria-label': 'Search apps' }, input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }} />
        <ToggleButtonGroup exclusive value={view} onChange={(_, next: View | null) => changeView(next)} aria-label="View">
          <ToggleButton value="grid" aria-label="Grid view"><GridView fontSize="small" /></ToggleButton>
          <ToggleButton value="list" aria-label="List view"><ViewList fontSize="small" /></ToggleButton>
        </ToggleButtonGroup>
      </>}
    >
      {error && <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={320} />}
      {data && groups.length === 0 && <Typography color="text.secondary">No apps match “{query.trim()}”.</Typography>}
      {groups.map((group) => <Group key={group.id} name={group.name} summary={group.summary} items={group.items} view={view} />)}
    </Page>
  );
}
