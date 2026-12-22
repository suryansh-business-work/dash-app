/** What the pages of the platform team's end to end and stress tests share: a settings page that saves under a version. */
import { errorMessage, formatDateTime, Loading, notifySuccess, orgApi, Problem, request, SectionHeader, useApi, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Saved } from './api.ts';
import { isConflict } from './common.tsx';

type Parts<T> = {
  saved: Saved<T>;
  /** Sends the settings under the version that was read; a conflict is shown in `banner`. */
  save: (settings: T) => Promise<void>;
  /** The warning that someone else saved first, with a way to read theirs. */
  banner: ReactNode;
  /** Who changed the settings last, and when. */
  footer: ReactNode;
};

function Loaded<T>({ saved, url, reload, children }: Readonly<{ saved: Saved<T>; url: string; reload: () => void; children: (parts: Parts<T>) => ReactNode }>) {
  const [conflict, setConflict] = useState('');
  const save = async (settings: T) => {
    try {
      await request(url, { method: 'PUT', body: { settings, version: saved.version } });
    } catch (error) {
      if (!isConflict(error)) throw error;
      setConflict(errorMessage(error));
      return;
    }
    notifySuccess('Settings saved.');
    reload();
  };
  const banner = conflict && <Alert severity="warning" action={<Button color="inherit" onClick={reload}>Reload</Button>}>{conflict}</Alert>;
  const footer = saved.updatedAt && <Typography variant="caption" color="text.secondary">Changed {formatDateTime(saved.updatedAt)} by {saved.updatedBy}</Typography>;
  return <>{children({ saved, save, banner, footer })}</>;
}

/** A page of settings of the platform team: loads them, and gives the form what it needs to save them. */
export function SavedPage<T>({ title, description, path, children }: Readonly<{ title: string; description: string; path: string; children: (parts: Parts<T>) => ReactNode }>) {
  const { org } = usePortal();
  const url = `${orgApi(org.slug)}/${path}`;
  const { data, error, reload } = useApi<Saved<T>>(url);
  return (
    <Stack spacing={1.5}>
      <SectionHeader title={title} description={description} />
      {error && <Problem error={error} retry={reload} />}
      {!data && !error && <Loading />}
      {data && <Loaded key={data.version} saved={data} url={url} reload={reload}>{children}</Loaded>}
    </Stack>
  );
}
