/** What the warm-up page tests share: the routes, and a plan, a mailbox and a domain as the server shapes them. */
import { API } from './fixtures.ts';
import type { Dashboard, Domain, Plan, WarmMailbox } from './warmupApi.ts';

export const W = `${API}/warmup`;

export const plan: Plan = {
  startPerDay: 5, rampPerDay: 2, maxPerDay: 40, replyRate: 30, weekdaysOnly: false, windowStart: '09:00', windowEnd: '19:00', timezone: 'Europe/London', label: 'Warm-up',
  languages: ['english'], pauseFailureRate: 3, tag: 'wu-4821', updatedAt: '2026-12-10T09:00:00Z',
};

export const mailbox = (id: string, more: Partial<WarmMailbox> = {}): WarmMailbox => ({
  id, email: `${id}@acme.com`, kind: 'gmail', enabled: true, status: 'warming', health: 96, startedAt: '2026-12-01T09:00:00Z', day: 8, todayQuota: 19, maxPerDay: null, replyRate: null,
  languages: [], lastError: '', lastErrorAt: '', sent7d: 80, inbox7d: 70, spam7d: 2, replies7d: 20, connection: `c-${id}`, warmup: null, ...more,
});

export const domain = (name: string, more: Partial<Domain> = {}): Domain => ({
  domain: name, score: 90, checkedAt: '2026-12-20T08:00:00Z', fixes: [],
  spf: { ok: true, record: 'v=spf1 include:_spf.google.com ~all' }, dkim: { ok: true, selector: 'google' }, dmarc: { ok: true, policy: 'quarantine', record: 'v=DMARC1; p=quarantine' },
  mx: { ok: true, hosts: ['aspmx.l.google.com', 'alt1.aspmx.l.google.com'] },
  blocklists: [{ name: 'Spamhaus', listed: false, checked: true }, { name: 'SpamCop', listed: false, checked: true }, { name: 'Barracuda', listed: false, checked: true }],
  ...more,
});

export const dashboard = (more: Partial<Dashboard> = {}): Dashboard => ({
  mailboxes: { total: 3, most: 100, enabled: 2, averageHealth: 94, byStatus: { warming: 1, ready: 1, 'needs-recovery': 0, paused: 1, error: 0 } },
  week: { sent: 120, replies: 30, failed: 3, skipped: 2, inbox: 90, promotions: 10, otherTab: 5, spam: 8, notFound: 2, waiting: 5 },
  chart: [{ date: '2026-12-22', sent: 20, replies: 5, spam: 1 }, { date: '2026-12-23', sent: 25, replies: 6, spam: 2 }],
  days: 14, domains: [domain('acme.com')], plan, ...more,
});
