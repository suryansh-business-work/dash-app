/** The Shop pages section: the pages themselves, and one the AI writes. It stays turned off until somebody read it. */
import { ModuleSection, notifySuccess, request, usePortal, type PortalRecord } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { text } from './api.ts';
import { AskDialog, useShop, type Ask } from './common.tsx';

const ASKS: Ask[] = [
  { key: 'title', label: 'Title', required: true, help: 'Like "Delivery" or "About us".' },
  { key: 'notes', label: 'What should be on it?', kind: 'long', help: 'Days, prices, addresses: the AI invents none. What is missing stands in square brackets.' },
];

export function PagesPage({ title }: Readonly<{ title: string }>) {
  const { api } = useShop();
  const module = usePortal().definition.modules.find((m) => m.id === 'pages')!;
  const [writing, setWriting] = useState(false);
  const [written, setWritten] = useState(0);
  return (
    <Stack spacing={1.5}>
      <ModuleSection key={written} module={module} title={title} level={1} />
      <Box><Button variant="outlined" color="inherit" sx={{ minHeight: 44 }} onClick={() => setWriting(true)}>Write a page with AI</Button></Box>
      {writing && (
        <AskDialog title="Write a page with AI" submitLabel="Write" asks={ASKS} onClose={() => setWriting(false)}
          description="The page is kept turned off, so shoppers do not see it. Read it, correct it, then turn it on."
          onSubmit={async (values) => {
            const page = await request<PortalRecord>(`${api}/pages/write`, { method: 'POST', body: values });
            setWritten((n) => n + 1);
            notifySuccess(`"${text(page, 'title')}" is written and turned off. Open it to read it.`);
          }} />
      )}
    </Stack>
  );
}
