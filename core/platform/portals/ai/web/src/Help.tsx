/** Where is it? A question in one's own words, or a word of a page's name, and links to the pages that the person may open. */
import { Card, errorMessage, Form, FormSubmit, FormText, SectionHeader, sectionPath, useDebounced, useParam, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { assistantPath, findTheWay, type HelpAnswer, type HelpPage } from './assistantApi.ts';
import { Words } from './assistantParts.tsx';
import { whereSchema } from './assistantSchemas.ts';
import { Columns, Empty, Loaded } from './common.tsx';

function Pages({ pages, label }: Readonly<{ pages: HelpPage[]; label: string }>) {
  return (
    <List disablePadding aria-label={label}>
      {pages.map((p) => (
        <ListItem key={p.url} disableGutters sx={{ display: 'block', py: 1 }}>
          <Link href={p.url} sx={{ fontWeight: 600, display: 'inline-flex', alignItems: 'center', minWidth: 44, minHeight: 44 }}>{p.label === p.portalName ? p.label : `${p.portalName}: ${p.label}`}</Link>
          {p.about && <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{p.about}</Typography>}
        </ListItem>
      ))}
    </List>
  );
}

function Answer({ found: f }: Readonly<{ found: HelpAnswer }>) {
  const { org } = usePortal();
  return (
    <Stack spacing={1.5} aria-live="polite">
      {f.answer && <Words>{f.answer}</Words>}
      {f.note && <Alert severity="info">{f.note}</Alert>}
      {f.closed && <Alert severity="warning">{f.closed}</Alert>}
      {f.pages.length > 0 ? <Pages pages={f.pages} label="Pages that fit" /> : !f.answer && <Empty>No page fits. Try other words, or look through the list.</Empty>}
      {f.articles.length > 0 && (
        <Box>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>Articles about this</Typography>
          {f.articles.map((a) => <Typography key={a.id} variant="body2">{a.title}</Typography>)}
          <Link component={RouterLink} to={sectionPath(org.slug, 'assistant')}>Ask the assistant about them</Link>
        </Box>
      )}
    </Stack>
  );
}

function Ask() {
  const { org } = usePortal();
  const [asked] = useParam('q');
  const [found, setFound] = useState<HelpAnswer | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const form = useSchemaForm(whereSchema, {
    defaultValues: { question: asked ?? '' },
    onSubmit: async ({ question }) => {
      setProblem(null);
      try {
        setFound(await findTheWay(org.slug, question));
      } catch (err) {
        setFound(null);
        setProblem(errorMessage(err));
      }
    },
  });
  return (
    <Card title="Ask where something is">
      <Stack spacing={2}>
        <Form form={form} spacing={1.5}>
          <FormText name="question" label="What do you want to do?" hint="In your own words and your own language, for example: send an invoice to a client." />
          <FormSubmit sx={{ alignSelf: 'flex-start' }}>Show me</FormSubmit>
        </Form>
        {problem && <Alert severity="error">{problem}</Alert>}
        {found && <Answer found={found} />}
      </Stack>
    </Card>
  );
}

function AllPages() {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const words = useDebounced(q, 300);
  return (
    <Card title="All pages">
      <Stack spacing={1}>
        <TextField label="Search pages" value={q} onChange={(e) => setQ(e.target.value)} size="small" />
        <Loaded<{ items: HelpPage[]; total: number }> path={assistantPath(org.slug, 'pages', { q: words })}>
          {({ items, total }) => (
            <>
              <Typography variant="caption" color="text.secondary">{words.trim() ? `${items.length} of ${total} pages you may open` : `${total} pages you may open`}</Typography>
              {items.length === 0 ? <Empty>No page fits these words.</Empty> : <Box sx={{ maxHeight: 560, overflowY: 'auto' }} tabIndex={0} role="region" aria-label="Pages"><Pages pages={items} label="All pages" /></Box>}
            </>
          )}
        </Loaded>
      </Stack>
    </Card>
  );
}

export function Help({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Finds the page for what you want to do, in every portal you may open." />
      <Columns><Ask /><AllPages /></Columns>
    </Stack>
  );
}
