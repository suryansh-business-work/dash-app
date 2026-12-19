/**
 * Secrets: every password, key and token the server's deploy generated, for dashapp's platform admins. The list shows
 * names, services and fingerprints; a value is fetched only when revealed, and each reveal is logged on the server.
 */
import { Card, formatDateTime, ScrollBox, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { revealSecret, secretsPath, type SecretList, type SecretRow } from './api.ts';
import { Empty, Loading, message, Problem } from './common.tsx';
import { UnlockCard } from './Unlock.tsx';

type Shown = { row: SecretRow; value: string | null; error: string | null };

export function Secrets({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  if (!session.user.admin) {
    return (
      <Stack spacing={2}>
        <SectionHeader title={title} />
        <Alert severity="info">Only dashapp platform admins can see the server's keys.</Alert>
      </Stack>
    );
  }
  return <SecretsTable title={title} org={org.slug} />;
}

function SecretsTable({ title, org }: Readonly<{ title: string; org: string }>) {
  const data = useApi<SecretList>(secretsPath(org));
  const [shown, setShown] = useState<Shown | null>(null);
  const [copied, setCopied] = useState(false);
  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const s = data.data!;

  const reveal = async (row: SecretRow) => {
    setCopied(false);
    setShown({ row, value: null, error: null });
    try {
      const r = await revealSecret(org, row.id);
      setShown({ row, value: r.value, error: null });
    } catch (e) {
      setShown({ row, value: null, error: message(e) });
    }
    data.reload();
  };
  const copy = async (value: string) => {
    await navigator.clipboard.writeText(value);
    setCopied(true);
  };
  const close = () => setShown(null);
  const value = shown?.value ?? null;

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Every password, key and token the server's deploy created. Values stay in a file on the server; each one is read only when you reveal it, and every reveal is logged. Keep a copy of the keys marked below somewhere safe outside the server."
      />
      {!s.configured ? (
        <Alert severity="warning">This server does not share its keys with the Tech portal yet. The next deploy sets it up.</Alert>
      ) : (
        <Card>
          {s.writtenAt && <Typography variant="body2" color="text.secondary" sx={{ px: 2, pt: 2 }}>Written by the last deploy on {formatDateTime(s.writtenAt)}.</Typography>}
          {s.secrets.length === 0 ? <Empty>No keys found.</Empty> : (
            <ScrollBox label="Server keys">
              <Table size="small" aria-label="Server keys">
                <TableHead>
                  <TableRow>
                    <TableCell>Service</TableCell>
                    <TableCell>Key</TableCell>
                    <TableCell>Fingerprint</TableCell>
                    <TableCell>File</TableCell>
                    <TableCell align="right">Value</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {s.secrets.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell>{row.service}</TableCell>
                      <TableCell>
                        <Typography variant="body2" sx={{ fontFamily: 'monospace' }}>{row.name}</Typography>
                        {row.note && <Typography variant="caption" color="warning.main">{row.note}</Typography>}
                      </TableCell>
                      <TableCell sx={{ fontFamily: 'monospace' }}>{row.fingerprint}</TableCell>
                      <TableCell sx={{ fontFamily: 'monospace' }}>{row.source}</TableCell>
                      <TableCell align="right">
                        <Button size="small" onClick={() => void reveal(row)} aria-label={`Reveal ${row.name} of ${row.service}`}>Reveal</Button>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          )}
        </Card>
      )}
      <UnlockCard org={org} />
      <Card title="Reveals">
        {s.reveals.length === 0 ? <Empty>No key has been revealed yet.</Empty> : (
          <ScrollBox label="Reveals">
            <Table size="small" aria-label="Reveals">
              <TableHead>
                <TableRow>
                  <TableCell>When</TableCell>
                  <TableCell>Key</TableCell>
                  <TableCell>By</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {s.reveals.map((r, i) => (
                  <TableRow key={`${r.at ?? ''}-${i}`}>
                    <TableCell>{r.at ? formatDateTime(r.at) : '—'}</TableCell>
                    <TableCell sx={{ fontFamily: 'monospace' }}>{r.name} <Typography component="span" variant="caption" color="text.secondary">({r.source})</Typography></TableCell>
                    <TableCell>{r.by}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
        )}
      </Card>
      <Dialog open={shown !== null} onClose={close} fullWidth maxWidth="sm">
        <DialogTitle>{shown?.row.name}</DialogTitle>
        <DialogContent>
          {shown?.error && <Alert severity="error">{shown.error}</Alert>}
          {shown && !shown.error && shown.value === null && <Loading />}
          {shown && value !== null && (
            <Stack spacing={1}>
              <Typography variant="body2" color="text.secondary">{shown.row.service} · {shown.row.source}</Typography>
              <Typography aria-label="Key value" sx={{ fontFamily: 'monospace', wordBreak: 'break-all', p: 1.5, bgcolor: 'action.hover', borderRadius: 1 }}>{value}</Typography>
              {copied && <Typography variant="caption" color="success.main">Copied.</Typography>}
            </Stack>
          )}
        </DialogContent>
        <DialogActions>
          {value !== null && <Button onClick={() => void copy(value)}>Copy</Button>}
          <Button onClick={close} variant="contained">Close</Button>
        </DialogActions>
      </Dialog>
    </Stack>
  );
}
