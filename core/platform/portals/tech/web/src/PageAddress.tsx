/** Where a public page is online: its address to copy, a new address, and taking it offline. */
import { Card, useConfirm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { publishPage, withdrawPage, type PageLink } from './api.ts';
import { copy, useAct } from './common.tsx';

type Props = Readonly<{
  title: string;
  /** The page in a sentence: "The status page is online." */
  name: string;
  /** Where publishing (POST) and taking offline (DELETE) go. */
  path: string;
  link: PageLink | null;
  canManage: boolean;
  /** What anybody with the address can do there. */
  opens: string;
  reload: () => void;
}>;

export function PageAddress({ title, name, path, link, canManage, opens, reload }: Props) {
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const publish = async () => {
    if (link && !(await confirm({ title: 'Give the page a new address?', message: 'The address you shared stops working at once.', confirmLabel: 'New address', destructive: true }))) return;
    await act(() => publishPage(path).then(reload), `The ${name} is online.`);
  };
  const withdraw = async () => {
    const sure = await confirm({ title: 'Take the page offline?', message: 'Its address stops working at once. Publishing again gives it a new one.', confirmLabel: 'Take offline', destructive: true });
    if (sure) await act(() => withdrawPage(path).then(reload), `The ${name} is offline.`);
  };
  return (
    <Card title={title}>
      {link ? (
        <Stack spacing={1.5}>
          <Link href={link.url} target="_blank" rel="noreferrer" sx={{ overflowWrap: 'anywhere' }}>{link.url}</Link>
          <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1 }}>
            <Button variant="outlined" color="inherit" onClick={() => void act(() => copy(link.url), 'Copied.')}>Copy address</Button>
            {canManage && <Button color="inherit" disabled={busy} onClick={() => void publish()}>New address</Button>}
            {canManage && <Button color="error" disabled={busy} onClick={() => void withdraw()}>Take offline</Button>}
          </Stack>
        </Stack>
      ) : (
        <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
          <Typography variant="body2">The page is not online yet. {canManage ? `Publishing gives it an address you can share; ${opens}` : 'An owner or admin can publish it.'}</Typography>
          {canManage && <Button variant="contained" color="inherit" disabled={busy} onClick={() => void publish()}>Publish the page</Button>}
        </Stack>
      )}
    </Card>
  );
}
