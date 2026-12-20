/** Identity documents: their own for everyone, and the review, the log and what is asked for owners and admins. */
import { SectionHeader, UrlTabs } from '@dashapp/platform-ui';
import Stack from '@mui/material/Stack';
import { useManager } from '../common.tsx';
import { Mine } from './Mine.tsx';
import { PaperLog } from './PaperLog.tsx';
import { PaperSettings } from './PaperSettings.tsx';
import { PaperQueue } from './Queue.tsx';

export function Identity({ title }: Readonly<{ title: string }>) {
  const manager = useManager();
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Documents that show who somebody is. Numbers and files are sealed, and opening one is written down." />
      {manager ? (
        <UrlTabs
          label={title}
          items={[
            { value: 'review', label: 'Review', content: <PaperQueue /> },
            { value: 'mine', label: 'My documents', content: <Mine /> },
            { value: 'log', label: 'Log', content: <PaperLog /> },
            { value: 'settings', label: 'What you ask', content: <PaperSettings /> },
          ]}
        />
      ) : <Mine />}
    </Stack>
  );
}
