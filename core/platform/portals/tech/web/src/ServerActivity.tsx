/** What was done with the server tools: every action with who asked for it, why, and how it ended. */
import { Card, StatusChip, usePortal, type Tone } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { History, Loaded, Rows } from './common.tsx';
import { toolPath, type Activity, type AuditLine } from './serverTools.ts';
import { at, JOBS, JobState, ToolPage } from './ServerTools.tsx';

const ABOUT = 'The server writes each action down before and after it happens, in a file no database restore can change. Logs keeps a second copy.';
const ACTIONS: Record<string, string> = {
  backup: 'Backup', restore: 'Restore', clone: 'Copy to staging', 'delete-backup': 'Deleted a backup', 'delete-old-backups': 'Deleted old backups', 'download-backup': 'Downloaded a backup',
  'upload-backup': 'Sent a backup file', start: 'Started', stop: 'Stopped', restart: 'Restarted', command: 'Command', 'read-log': 'Read a log', 'remove-installers': 'Removed installers',
  'app-build': 'Build of apps', 'stop-build': 'Stopped a build', 'download-app': 'Downloaded an app',
};
const ENDS: Record<AuditLine['outcome'], { label: string; tone: Tone }> = {
  asked: { label: 'Asked', tone: 'neutral' }, done: { label: 'Done', tone: 'good' }, refused: { label: 'Refused', tone: 'warn' }, failed: { label: 'Failed', tone: 'bad' },
};
const small = (text: string) => <Typography variant="caption" color="text.secondary" component="div" sx={{ overflowWrap: 'anywhere' }}>{text}</Typography>;

export function ServerActivity({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  return (
    <ToolPage title={title} description={ABOUT}>
      {(now) => (
        <Loaded<Activity> path={toolPath(org.slug, 'audit')}>
          {({ lines, jobs }, reload) => (
            <>
              <Card title="Actions" action={<Button variant="outlined" color="inherit" onClick={reload}>Read again</Button>}>
                <Rows
                  label="Actions" head={['When', 'What', 'On', 'Who', 'State']} empty="Nothing was done yet."
                  rows={lines.map((l, i) => ({
                    key: `${l.at}-${i}`,
                    cells: [at(l.at), ACTIONS[l.action] ?? l.action, l.target, <div key="w">{l.by}{small(l.reason)}</div>, <div key="s"><StatusChip {...ENDS[l.outcome]} />{small(l.detail)}</div>],
                  }))}
                />
              </Card>
              <Card title="Backups, restores and copies">
                <Rows
                  label="Jobs" head={['Started', 'What', 'On', 'Who', 'State', 'Ended']} empty="None has run yet."
                  rows={jobs.map((j) => ({
                    key: j.id,
                    cells: [at(j.startedAt), JOBS[j.kind], j.what, <div key="w">{j.by}{small(j.reason)}</div>, <div key="s"><JobState status={j.status} />{small(j.error)}</div>, at(j.finishedAt)],
                  }))}
                />
              </Card>
              <Card title="Schedules and rules"><History lines={now.history} empty="No schedule or rule was changed yet." /></Card>
            </>
          )}
        </Loaded>
      )}
    </ToolPage>
  );
}
