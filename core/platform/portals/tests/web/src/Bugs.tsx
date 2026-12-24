/** Bugs: a table, and one bug at its own address with `?bug=`, so it survives a reload and can be bookmarked or sent. */
import { ModuleDataTable, SectionHeader, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { BugDetail } from './BugDetail.tsx';
import { BugForm } from './BugForm.tsx';
import { ProjectFilter, useUrl } from './common.tsx';

export function Bugs({ title }: Readonly<{ title: string }>) {
  const { definition } = usePortal();
  const url = useUrl();
  const [adding, setAdding] = useState(false);
  const open = url.get('bug');
  if (open) return <BugDetail key={open} id={open} />;
  const project = url.get('project');
  return (
    <Stack spacing={1.5}>
      <SectionHeader
        title={title} description="What is broken, how often it was seen and where. Press a bug to open its page."
        actions={<><ProjectFilter /><Button variant="contained" onClick={() => setAdding(true)}>New bug</Button></>}
      />
      <ModuleDataTable
        module={definition.modules.find((m) => m.id === 'bugs')!} tableId="tests.bugs" onRowClick={(b) => url.set({ bug: b.id })} emptyText="No bugs here."
        externalFilters={project ? [{ field: 'project', op: 'eq', value: project }] : []}
      />
      {adding && (
        <BugForm
          start={project ? { project } : {}} onClose={() => setAdding(false)}
          onSaved={(saved) => { setAdding(false); url.set({ bug: saved.id }); }}
        />
      )}
    </Stack>
  );
}
