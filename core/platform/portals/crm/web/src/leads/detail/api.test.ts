import { mockApi } from '@dashapp/platform-ui/testing';
import { describe, expect, it } from 'vitest';
import { CRM } from '../../fixtures.ts';
import { callSetup, campaignsPath, idsOf, seedValue } from './api.ts';
import { scoreSocialChats } from './tabsApi.ts';

describe('lead page calls', () => {
  it('loads the call setup', async () => {
    const api = mockApi({ [`GET ${CRM}/calls/setup`]: { configured: false, providers: [] } });
    expect(await callSetup('acme')).toEqual({ configured: false, providers: [] });
    expect(api.calls).toHaveLength(1);
  });

  it('names the files of an email by their ids', () => {
    expect(idsOf([{ id: 'f1', name: 'menu.pdf', mime: 'application/pdf', size: 9 }])).toEqual(['f1']);
  });

  it('builds the campaigns path with only the filters that are set', () => {
    expect(campaignsPath('acme', 'l 1')).toBe(`${CRM}/leads/l%201/campaigns`);
    expect(campaignsPath('acme', 'l1', { channel: '', page: 1 })).toBe(`${CRM}/leads/l1/campaigns`);
    expect(campaignsPath('acme', 'l1', { channel: 'sms', page: 3, pageSize: 10 })).toBe(`${CRM}/leads/l1/campaigns?channel=sms&page=3&pageSize=10`);
  });

  it('asks the AI to score social chats, forced or not', async () => {
    const api = mockApi({ [`POST ${CRM}/leads/l1/social/score`]: { threads: [], scored: 2 } });
    expect(await scoreSocialChats('acme', 'l1')).toEqual({ threads: [], scored: 2 });
    await scoreSocialChats('acme', 'l1', true);
    expect(api.calls.map((c) => c.body)).toEqual([{ force: false }, { force: true }]);
  });

  it('leaves an email or name placeholder empty when the lead has neither', () => {
    expect(seedValue('reply_email', {}, {})).toBe('');
    expect(seedValue('first_name', {}, {})).toBe('');
  });
});
