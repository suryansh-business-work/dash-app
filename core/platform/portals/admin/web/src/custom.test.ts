import { describe, expect, it } from 'vitest';
import { Approvals } from './Approvals.tsx';
import { custom } from './custom.tsx';
import { definition } from './fixtures.ts';
import { Benefits, Plans } from './Membership.tsx';

describe('custom sections', () => {
  it('maps every custom section of portal.json to its page', () => {
    expect(Object.keys(custom).sort()).toEqual([
      'access-changes', 'app-settings', 'approvals', 'badge-awards', 'badges', 'benefits', 'branding', 'categories', 'departments', 'email-validations', 'identity', 'live', 'locations', 'member-history',
      'members', 'partner-onboarding', 'partners', 'plans', 'policies', 'role-history', 'roles', 'service-areas', 'subscribers', 'team-calls', 'team-chat', 'upload-settings', 'users-dashboard', 'waitlist',
    ]);
    expect(Object.keys(custom).sort()).toEqual(definition.sections.filter((s) => s.kind === 'custom').map((s) => s.id).sort());
    expect(custom.approvals).toBe(Approvals);
    expect(custom.plans).toBe(Plans);
    expect(custom.benefits).toBe(Benefits);
  });
});
