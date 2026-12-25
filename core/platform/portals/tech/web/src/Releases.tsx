/** Releases: whether the errors rose after each one, which errors began with it, its notes, and the records themselves. */
import { Card, DetailDrawer, formatDateTime, KeyValues, PanelSection, SectionHeader, StatusChip, useParam, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import { comparePath, type ReleaseRow } from './api.ts';
import { EmbeddedModule, Loaded, Rows, Status } from './common.tsx';
import { AboutMeetings } from './Meetings.tsx';
import { ReleaseNotes } from './ReleaseNotes.tsx';
import { ENVIRONMENT_LABELS } from './schemas.ts';

const LIVE = ['releases', 'error-groups'];

/** How the deploy of a release went, as the build server told it. */
function Deploy({ release: r }: Readonly<{ release: ReleaseRow | undefined }>) {
  if (!r?.startedAt && !r?.smokeTest && !r?.runUrl && !r?.services?.length) return null;
  const time = (at: string | null | undefined) => at && formatDateTime(at);
  return (
    <PanelSection title="Deploy">
      <KeyValues
        items={[
          ['State', <Status key="s" value={r.status} />], ['Smoke test', r.smokeTest && <Status key="t" value={r.smokeTest} />], ['Services', r.services?.join(', ')],
          ['Started', time(r.startedAt)], ['Ended', time(r.finishedAt)],
          ['Run', r.runUrl && <Link key="u" href={r.runUrl} target="_blank" rel="noreferrer">Open on the build server</Link>],
        ]}
      />
    </PanelSection>
  );
}

export function Releases({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const [opened, setOpened] = useParam('release');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="What shipped, and what it did to the errors. A build server can add releases itself with an API key, and the notes go out by email." />
      <Loaded<{ items: ReleaseRow[]; days: number }> path={comparePath(org.slug)} live={LIVE}>
        {({ items, days }) => (
          <>
            <Card title="Before and after">
              <Rows
                label="Before and after" empty="No release to compare yet."
                head={['Release', 'Environment', 'State', 'Released', `${days} days before`, `${days} days after`, 'Errors', 'Began with it', 'Notes']}
                rows={items.map((r) => ({
                  key: r.id,
                  cells: [
                    r.name ? `${r.release} (${r.name})` : r.release, ENVIRONMENT_LABELS[r.environment], <Status key="s" value={r.status} />, r.releaseDate, r.before, r.after,
                    r.worse ? <StatusChip key="w" label="Rose" tone="bad" /> : <StatusChip key="w" label="Did not rise" tone="good" />,
                    r.began.map((e) => e.title).join(', ') || '—',
                    <Button key="n" color="inherit" aria-label={`Notes of ${r.release}, ${ENVIRONMENT_LABELS[r.environment]}`} onClick={() => setOpened(r.id)}>Notes</Button>,
                  ],
                }))}
              />
            </Card>
            <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={`Release ${items.find((r) => r.id === opened)?.release ?? ''}`} width="md">
              {opened && (
                <Stack spacing={2}>
                  <Deploy release={items.find((r) => r.id === opened)} />
                  <ReleaseNotes id={opened} />
                  <AboutMeetings key={opened} module="releases" id={opened} title="Meeting notes" />
                </Stack>
              )}
            </DetailDrawer>
          </>
        )}
      </Loaded>
      <EmbeddedModule module="releases" title="All releases" />
    </Stack>
  );
}
