import { downloadBlob, errorMessage, notifyError, notifyWarning, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import { useState } from 'react';
import { analyticsApi, type DepartmentArea, type TechnicalArea } from './api.ts';
import { useRight } from './rights.ts';

/** What the server writes as a file; each export is in the audit log. */
export type ExportWhat = 'events' | 'sessions' | 'screens' | 'clicks' | 'product' | 'growth' | 'revenue' | 'costs' | 'tracker' | 'installs' | DepartmentArea | TechnicalArea;

const FORMATS = [
  ['csv', 'CSV'],
  ['xlsx', 'Excel'],
  ['json', 'JSON'],
] as const;

/** Export for who may download (owners, admins and members with a grant): what the page shows for its period and filters, as a file. `path` is for what has an address of its own. */
export function ExportButton({ what, query, path }: Readonly<{ what: ExportWhat | 'dashboard'; query: string; path?: string }>) {
  const { org } = usePortal();
  const may = useRight('export');
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [busy, setBusy] = useState(false);
  if (!may) return null;

  const save = async (format: string) => {
    setAnchor(null);
    setBusy(true);
    try {
      const response = await fetch(`${path ?? analyticsApi(org.slug, `export/${what}`)}?${query}&format=${format}`, { credentials: 'same-origin' });
      if (!response.ok) {
        const told = (await response.json().catch(() => ({}))) as { error?: string };
        throw new Error(told.error ?? 'The export failed. Try again.');
      }
      downloadBlob(await response.blob(), `analytics-${what}.${format}`);
      if (response.headers.get('x-export-truncated')) notifyWarning('The file was cut: it holds the first part only. Choose a shorter period for all of it.');
    } catch (error) {
      notifyError(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Button color="inherit" variant="outlined" disabled={busy} aria-haspopup="menu" aria-expanded={anchor !== null} onClick={(e) => setAnchor(e.currentTarget)}>
        {busy ? 'Exporting…' : 'Export'}
      </Button>
      <Menu anchorEl={anchor} open={anchor !== null} onClose={() => setAnchor(null)}>
        {FORMATS.map(([format, label]) => <MenuItem key={format} onClick={() => void save(format)}>{label}</MenuItem>)}
      </Menu>
    </>
  );
}
