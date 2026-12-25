/** What an email template said before: each version with who saved it and how it looks, to go on from. */
import { DetailDrawer, errorMessage, formatDateTime, HtmlPreview, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { render, type Rendered, type RenderInput, type TemplateVersion, versionsPath } from './api.ts';
import { Empty, Loading, Problem } from './common.tsx';

function Look({ org, input }: Readonly<{ org: string; input: RenderInput }>) {
  const [look, setLook] = useState<Rendered | string | null>(null);
  const asked = JSON.stringify(input);
  useEffect(() => {
    let live = true;
    render(org, JSON.parse(asked) as RenderInput)
      .catch((e: unknown) => errorMessage(e))
      .then((r) => { if (live) setLook(r); });
    return () => { live = false; };
  }, [org, asked]);
  if (!look) return <Loading />;
  if (typeof look === 'string') return <Alert severity="error">{look}</Alert>;
  return (
    <>
      <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>Subject: {look.subject}</Typography>
      <HtmlPreview html={look.html} title="Earlier version" height={420} />
    </>
  );
}

type Props = Readonly<{
  org: string; id: string; name: string;
  inputOf: (v: TemplateVersion) => RenderInput;
  onUse: (v: TemplateVersion) => void;
  onClose: () => void;
}>;

export function EmailVersions({ org, id, name, inputOf, onUse, onClose }: Props) {
  const { data, error, reload } = useApi<{ items: TemplateVersion[] }>(versionsPath(org, id));
  const [chosen, setChosen] = useState<TemplateVersion | null>(null);
  return (
    <DetailDrawer open onClose={onClose} title="Earlier versions" subtitle={name}>
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data?.items.length === 0 && <Empty>No earlier version. One is kept whenever the text changes.</Empty>}
      {data && data.items.length > 0 && (
        <Stack spacing={2}>
          <List dense aria-label="Earlier versions">
            {data.items.map((v) => (
              <ListItem key={v.version} disablePadding>
                <ListItemButton selected={v === chosen} onClick={() => setChosen(v)}>
                  <ListItemText primary={v.subject} secondary={`${formatDateTime(v.at)} · ${v.by}`} />
                </ListItemButton>
              </ListItem>
            ))}
          </List>
          {chosen && (
            <Stack spacing={1}>
              <Look key={chosen.version} org={org} input={inputOf(chosen)} />
              <Box><Button variant="contained" onClick={() => onUse(chosen)}>Go on from this version</Button></Box>
            </Stack>
          )}
        </Stack>
      )}
    </DetailDrawer>
  );
}
