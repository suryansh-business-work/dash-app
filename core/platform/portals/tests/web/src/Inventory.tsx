/** Where a project has tests and mocks, and where it has none, as the CI counted them. */
import { Card, DataTable, Empty, formatDateTime, Loading, orgApi, Problem, SectionHeader, StatTile, StatusChip, useApi, usePortal, withQuery } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { textOf, type InventoryAnswer, type InventoryCount } from './api.ts';
import { SelectField, To, useLink, WithProject } from './common.tsx';

function Counted({ count }: Readonly<{ count: InventoryCount }>) {
  const { places } = count;
  const all = (key: 'files' | 'tests' | 'mocks') => places.reduce((n, p) => n + p[key], 0);
  const bare = places.filter((p) => p.files > 0 && p.tests === 0).length;
  return (
    <Card title="By place">
      <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>{[count.commit.slice(0, 10), formatDateTime(count.at)].filter(Boolean).join(' · ')}</Typography>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(140px, 1fr))', gap: 1, mb: 1.5 }}>
        <StatTile label="Tests" value={all('tests')} />
        <StatTile label="Mocks" value={all('mocks')} />
        <StatTile label="Source files" value={all('files')} />
        <StatTile label="Places without a test" value={bare} />
      </Box>
      <DataTable
        tableId="tests.inventory" ariaLabel="Tests and mocks by place" savedViews={false} rows={places} getRowId={(p) => p.name} emptyText="Nothing was counted."
        columns={[
          { field: 'name', header: 'Place' },
          { field: 'files', header: 'Source files', type: 'number', align: 'right' },
          { field: 'tests', header: 'Tests', type: 'number', align: 'right', render: (p) => (p.files > 0 && p.tests === 0 ? <StatusChip label="None" tone="warn" /> : p.tests) },
          { field: 'mocks', header: 'Mocks', type: 'number', align: 'right' },
        ]}
      />
    </Card>
  );
}

function Filled({ project, main, picker }: Readonly<{ project: string; main: string; picker: ReactNode }>) {
  const { org } = usePortal();
  const link = useLink();
  const [picked, setPicked] = useState<string | null>(null);
  const { data, error, reload } = useApi<InventoryAnswer>(withQuery(`${orgApi(org.slug)}/inventory`, new URLSearchParams({ project }).toString()));
  const counts = data?.counts ?? [];
  const count = counts.find((c) => c.branch === (picked ?? main)) ?? counts[0];
  return (
    <>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        {picker}
        {count && <SelectField label="Branch" width={200} options={counts.map((c) => ({ value: c.branch, label: c.branch || 'No branch' }))} value={count.branch} onChange={setPicked} />}
      </Stack>
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && !count && <Empty>Nothing was counted yet. Let your CI count the tests and mocks: see <To inText href={link('ci', { selectedtab: 'format' })}>Connect your CI</To>.</Empty>}
      {count && <Counted key={count.branch} count={count} />}
    </>
  );
}

export function Inventory({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description="How many tests and mocks each part of the code has, and which parts have no test." />
      <WithProject>{(project, picker) => <Filled key={project.id} project={project.id} main={textOf(project, 'defaultBranch')} picker={picker} />}</WithProject>
    </Stack>
  );
}
