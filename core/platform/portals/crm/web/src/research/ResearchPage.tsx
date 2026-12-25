/**
 * Leads → Lead research: the review queue, the discoveries, the map search and the repeating discoveries, as tabs kept in the URL.
 * `?job=<id>` filters the queue to one discovery.
 */
import { SectionHeader, TAB_PARAM, UrlTabs, usePortal } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { useCallback, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import type { DiscoveryList } from './api.ts';
import { DiscoveriesPanel } from './Discoveries.tsx';
import { PlacesPanel } from './PlacesPanel.tsx';
import { RepeatsPanel } from './Repeats.tsx';
import { ReviewQueue } from './ReviewQueue.tsx';

export function ResearchPage({ title }: Readonly<{ title: string }>) {
  const org = usePortal().org.slug;
  const [params, setParams] = useSearchParams();
  const [labels, setLabels] = useState<Record<string, string>>({});
  const onLoaded = useCallback((d: DiscoveryList) => setLabels(Object.fromEntries(d.jobs.map((j) => [j.id, j.label]))), []);
  const show = (job: string) => {
    const p = new URLSearchParams(params);
    p.set(TAB_PARAM, 'queue');
    p.set('job', job);
    setParams(p);
  };
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Possible leads found by discoveries, agents or people, scored and checked for duplicates before anyone adds them to the CRM." />
      <UrlTabs
        label="Lead research"
        items={[
          { value: 'queue', label: 'Review queue', content: <ReviewQueue jobLabel={(id) => labels[id] ?? id} /> },
          { value: 'discoveries', label: 'Discoveries', content: <DiscoveriesPanel org={org} onShow={show} onLoaded={onLoaded} /> },
          { value: 'map', label: 'Map search', content: <PlacesPanel org={org} /> },
          { value: 'repeats', label: 'Repeats', content: <RepeatsPanel org={org} onShow={show} /> },
        ]}
      />
    </Stack>
  );
}
