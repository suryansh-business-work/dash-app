/**
 * Sites: every site of the organization, and one site's workspace (its pages, components, collections, design system,
 * code, search engines, languages and domains) with the design screen for a page or component (`?site=<id>&tab=<tab>&doc=<id>`).
 */
import { SectionHeader, StatusChip, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { deleteRecord, siteApi, txt, type DesignKind, type Rec, type SiteCounts } from '../api.ts';
import { day, Field, Loaded, many, Nothing, RowMenu, strings, useAct, useParam, useRecords, useSite } from '../common.tsx';
import { CollectionsTab } from './CollectionsTab.tsx';
import { ComponentsTab } from './ComponentsTab.tsx';
import { Designer } from './Designer.tsx';
import { Domains } from './Domains.tsx';
import { Languages } from './Languages.tsx';
import { PagesTab } from './PagesTab.tsx';
import { SearchEngines } from './SearchEngines.tsx';
import { SiteDesign } from './SiteDesign.tsx';
import { SettingsHistory } from './SettingsHistory.tsx';
import { COLLECTIONS, SiteDialog } from './SiteDialog.tsx';

const TABS = [['pages', 'Pages'], ['components', 'Components'], ['collections', 'Collections'], ['design', 'Design system'], ['code', 'Code'], ['search', 'Search engines'], ['languages', 'Languages'], ['domains', 'Domains']] as const;
type TabId = (typeof TABS)[number][0];

export function Sites({ title }: Readonly<{ title: string }>) {
  const { org } = useSite();
  const act = useAct();
  const state = useRecords('sites');
  const counts = useApi<{ sites: Record<string, SiteCounts> }>(siteApi(org, 'sites-overview'));
  const [site, setSite] = useParam('site');
  const [q, setQ] = useState('');
  const [editing, setEditing] = useState<Rec | 'new' | null>(null);
  const reload = () => { state.reload(); counts.reload(); };
  const remove = (s: Rec) => act(() => deleteRecord(org, 'sites', s), {
    done: `${txt(s, 'name')} is deleted`,
    ask: { title: `Delete ${txt(s, 'name')}?`, message: 'Only a site without pages, components, entries and menu links can be deleted.', confirmLabel: 'Delete', destructive: true },
  }).then((ok) => { if (ok) reload(); });
  const word = q.trim().toLowerCase();
  const matches = (s: Rec) => [txt(s, 'name'), txt(s, 'key'), ...strings(s.values.domains)].join(' ').toLowerCase().includes(word);

  return (
    <Stack spacing={2}>
      <Loaded state={state}>
        {(data) => {
          const chosen = site ? data.find((s) => s.id === site) : undefined;
          if (site && !chosen) return <Typography>This site no longer exists. <Button onClick={() => setSite(null)}>Back to sites</Button></Typography>;
          if (chosen) return <Workspace site={chosen} onBack={() => setSite(null)} onEdit={() => setEditing(chosen)} onChanged={reload} />;
          const shown = data.filter(matches);
          return (
            <>
              <SectionHeader title={title} description="Your websites. Open one to design its pages and components." actions={<Button variant="contained" onClick={() => setEditing('new')}>New site</Button>} />
              {data.length > 1 && <Box sx={{ maxWidth: 360 }}><Field label="Search sites" value={q} onChange={setQ} type="search" /></Box>}
              {shown.length === 0 ? <Nothing>{data.length ? 'No site matches.' : 'No sites yet. Add one to start building pages.'}</Nothing> : (
                <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr', lg: 'repeat(3, 1fr)' }, gap: 1.5 }}>
                  {shown.map((s) => (
                    <SiteCard key={s.id} site={s} counts={counts.data?.sites[s.id]} onOpen={() => setSite(s.id)} onEdit={() => setEditing(s)} onDelete={() => void remove(s)} />
                  ))}
                </Box>
              )}
            </>
          );
        }}
      </Loaded>
      {editing && <SiteDialog site={editing === 'new' ? null : editing} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); reload(); }} />}
    </Stack>
  );
}

function SiteCard({ site: s, counts, onOpen, onEdit, onDelete }: Readonly<{ site: Rec; counts: SiteCounts | undefined; onOpen: () => void; onEdit: () => void; onDelete: () => void }>) {
  const domains = strings(s.values.domains);
  const name = txt(s, 'name');
  return (
    <Paper variant="outlined" sx={{ p: 2 }}>
      <Stack spacing={1}>
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
          <Typography variant="h3" component="h2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{name}</Typography>
          <StatusChip label={s.values.active === false ? 'Off' : 'Live'} tone={s.values.active === false ? 'neutral' : 'good'} />
          <RowMenu name={name} actions={[{ label: 'Delete', onClick: onDelete, danger: true }]} />
        </Stack>
        <Typography variant="caption" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{domains.join(', ') || `Key ${txt(s, 'key')}`}</Typography>
        {counts && (
          <Typography variant="body2">
            {many(counts.pages, 'page', 'pages')} ({counts.published} live), {many(counts.components, 'component', 'components')}, {many(counts.entries, 'entry', 'entries')}
            {counts.lastPublishedAt && <Typography component="span" variant="caption" color="text.secondary" sx={{ display: 'block' }}>Last published {day(counts.lastPublishedAt)}</Typography>}
          </Typography>
        )}
        <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>
          {strings(s.values.collections).map((c) => <StatusChip key={c} label={COLLECTIONS.find(([k]) => k === c)?.[1] ?? c} tone="info" />)}
        </Stack>
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
          <Button variant="contained" onClick={onOpen}>Open {name}</Button>
          <Button onClick={onEdit}>Settings</Button>
          {domains[0] && <Button href={`https://${domains[0]}`} target="_blank" rel="noopener noreferrer">Visit</Button>}
        </Stack>
      </Stack>
    </Paper>
  );
}

function Workspace({ site, onBack, onEdit, onChanged }: Readonly<{ site: Rec; onBack: () => void; onEdit: () => void; onChanged: () => void }>) {
  const [history, setHistory] = useState(false);
  const [tab, setTab] = useParam('tab');
  const [doc, setDoc] = useParam('doc');
  const current: TabId = (TABS.find(([t]) => t === tab)?.[0]) ?? 'pages';
  // A site without collections has no pages of theirs to design.
  if (doc && (current === 'pages' || current === 'components' || (current === 'collections' && strings(site.values.collections).length))) {
    const kind: DesignKind = current === 'components' ? 'fragments' : 'pages';
    return <Designer kind={kind} id={doc} onClose={() => setDoc(null)} />;
  }
  return (
    <Stack spacing={2}>
      <SectionHeader title={txt(site, 'name')} description={strings(site.values.domains).join(', ') || undefined}
        actions={<Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}><Button color="inherit" onClick={onBack}>All sites</Button><Button onClick={() => setHistory(true)}>Earlier settings</Button><Button onClick={onEdit}>Settings</Button></Stack>} />
      <Tabs value={current} onChange={(_, v: TabId) => setTab(v)} variant="scrollable" allowScrollButtonsMobile aria-label="Parts of the site">
        {TABS.map(([id, label]) => <Tab key={id} value={id} label={label} />)}
      </Tabs>
      {current === 'pages' && <PagesTab site={site} onOpen={setDoc} />}
      {current === 'components' && <ComponentsTab site={site} onOpen={setDoc} />}
      {current === 'collections' && <CollectionsTab site={site} onOpen={setDoc} />}
      {current === 'design' && <SiteDesign site={site.id} section="design" />}
      {current === 'code' && <SiteDesign site={site.id} section="code" />}
      {current === 'search' && <SearchEngines site={site.id} />}
      {current === 'languages' && <Languages site={site.id} />}
      {current === 'domains' && <Domains site={site.id} />}
      {history && <SettingsHistory site={site} onClose={() => setHistory(false)} onRestored={() => { setHistory(false); onChanged(); }} />}
    </Stack>
  );
}
