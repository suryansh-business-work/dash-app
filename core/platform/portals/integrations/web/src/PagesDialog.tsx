import { errorMessage } from '@dashapp/platform-ui';
import { Alert, Button, Chip, Stack, Typography } from '@mui/material';
import { useCallback, useEffect, useState } from 'react';
import { runWork } from './api.ts';
import { ListDialog, Rows } from './LogDialogs.tsx';
import type { Connection, SocialPage } from './types.ts';

/** The Pages the sign-in reaches, and which one the connection posts as. */
export function PagesDialog({ org, connection, onClose }: Readonly<{ org: string; connection: Connection; onClose: () => void }>) {
  const [pages, setPages] = useState<SocialPage[] | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(
    () => runWork<{ pages: SocialPage[] }>(org, connection.id, 'social.pages').then((r) => setPages(r.pages), (err: Error) => setError(err)),
    [org, connection.id],
  );
  useEffect(() => void load(), [load]);

  async function choose(page: SocialPage) {
    setBusy(true);
    try {
      await runWork(org, connection.id, 'social.choose-page', { page: page.id });
      setSaid({ ok: true, text: `Posts go out as ${page.name} from now on.` });
      await load();
    } catch (err) {
      setSaid({ ok: false, text: errorMessage(err) });
    }
    setBusy(false);
  }

  return (
    <ListDialog title={`Choose the Page · ${connection.name}`} note="Only Pages shared with the app when you signed in are here. Press Authorize again to add one." error={error} loading={!pages && !error} empty={pages?.length === 0 ? 'No Page you can post to.' : null} onClose={onClose}>
      {said && <Alert severity={said.ok ? 'success' : 'error'} sx={{ mb: 1 }}>{said.text}</Alert>}
      <Rows>
        {(pages ?? []).map((p) => (
          <Stack component="li" key={p.id} direction="row" sx={{ alignItems: 'center', gap: 1, py: 0.5 }}>
            <Typography variant="body2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{p.name}</Typography>
            {p.chosen ? (
              <Chip size="small" label="In use" color="success" variant="outlined" />
            ) : (
              <Button size="small" disabled={busy} aria-label={`Post as ${p.name}`} onClick={() => void choose(p)}>Post as this Page</Button>
            )}
          </Stack>
        ))}
      </Rows>
    </ListDialog>
  );
}
