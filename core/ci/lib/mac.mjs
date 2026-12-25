// Which runs to start again because GitHub had no free Mac for them.
export const MOST_TRIES = 8;
const LOST = /not acquired by Runner/i;

/** Jobs that ended without a machine: only these can be GitHub's queue and not a fault of ours. */
export const lostJobs = (jobs) =>
  jobs.filter((j) => ['cancelled', 'failure'].includes(j.conclusion) && !j.runner_id && j.labels.some((l) => l.startsWith('macos')));

/** Did GitHub say itself that it found no machine? (A job somebody cancelled has none either.) */
export const noMachine = (annotations) => annotations.some((a) => LOST.test(a.message ?? ''));

/** The ended runs worth a look: the newest of their workflow, branch and event, and not tried too often. */
export function candidates(runs) {
  const seen = new Set();
  return runs.filter((r) => {
    const key = `${r.workflow_id} ${r.head_branch} ${r.event}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return r.status === 'completed' && !['success', 'skipped'].includes(r.conclusion) && r.run_attempt < MOST_TRIES;
  });
}
