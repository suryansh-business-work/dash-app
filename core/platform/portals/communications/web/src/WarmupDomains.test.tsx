import { mockApi, renderPage, sessionAs } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { definition } from './fixtures.ts';
import { checksOf, WarmupDomains } from './WarmupDomains.tsx';
import { domain, W } from './warmupFixtures.ts';

const PATH = `GET ${W}/domains`;
const boss = sessionAs('communications', 'admin', 'boss@acme.com');
const open = (answer: unknown) => {
  const api = mockApi({ [PATH]: answer });
  renderPage(<WarmupDomains />, { definition, session: boss });
  return api;
};
const card = async (name: string) => within((await screen.findByRole('heading', { name })).closest('.MuiPaper-root') as HTMLElement);
const none = { ok: false, record: null };

describe('warm-up domains', () => {
  it('shows each check of a good domain', async () => {
    open({ items: [domain('acme.com')] });
    const c = await card('acme.com');
    expect(c.getByText('90 / 100')).toBeInTheDocument();
    expect(c.getByText(/^Checked .* It is checked again every day\.$/)).toBeInTheDocument();
    expect(c.getByText('Found (google)')).toBeInTheDocument();
    expect(c.getByText('Found, policy quarantine')).toBeInTheDocument();
    expect(c.getByText('2 mail servers')).toBeInTheDocument();
    expect(c.getByText('Clean on 3 of 3')).toBeInTheDocument();
    expect(c.queryByText('What to fix')).not.toBeInTheDocument();
    expect(c.getByRole('button', { name: 'Check again: acme.com' })).toBeInTheDocument();
  });

  it('says what is wrong and what to fix', async () => {
    open({
      items: [domain('bad.com', {
        score: 20, fixes: ['Add an SPF record.', 'Publish a DMARC record.'], spf: { ...none }, dkim: { ok: false, selector: null }, dmarc: { ok: false, policy: '', record: null }, mx: { ok: false, hosts: [] },
        blocklists: [{ name: 'Spamhaus', listed: true, checked: true }, { name: 'SpamCop', listed: false, checked: true }],
      }), domain('soft.com', { dmarc: { ok: true, policy: 'none', record: 'v=DMARC1; p=none' }, mx: { ok: true, hosts: ['mx.soft.com'] }, blocklists: [{ name: 'Spamhaus', listed: false, checked: false }] }),
      domain('plain.com', { dmarc: { ok: true, policy: '', record: 'v=DMARC1' }, blocklists: undefined })],
    });
    const bad = await card('bad.com');
    expect(bad.getByText('Not found')).toBeInTheDocument();
    expect(bad.getByText('No mail server')).toBeInTheDocument();
    expect(bad.getByText('Listed on Spamhaus')).toBeInTheDocument();
    expect(bad.getByText('What to fix')).toBeInTheDocument();
    expect(bad.getByText('Add an SPF record.')).toBeInTheDocument();
    expect(bad.getAllByText('Missing')).toHaveLength(2);
    const soft = await card('soft.com');
    expect(soft.getByText('Found, policy none')).toBeInTheDocument();
    expect(soft.getByText('1 mail server')).toBeInTheDocument();
    expect(soft.getByText('Could not be checked')).toBeInTheDocument();
    const plain = await card('plain.com');
    expect(plain.getAllByText('Found')).toHaveLength(2);
    expect(plain.getByText('Could not be checked')).toBeInTheDocument();
  });

  it('checks a domain again, and says when that fails', async () => {
    const api = open({ items: [domain('acme.com', { score: null, checkedAt: null, spf: undefined, dkim: undefined, dmarc: undefined, mx: undefined, blocklists: undefined })] });
    const c = await card('acme.com');
    expect(c.getByText('Not checked yet')).toBeInTheDocument();
    expect(c.getByText(/^Not checked yet\. It is checked within a few minutes/)).toBeInTheDocument();
    const CHECK = `POST ${W}/domains/check`;
    api.set(CHECK, { status: 429, body: { error: 'Wait a minute before checking again.' } });
    await userEvent.click(c.getByRole('button', { name: 'Check now: acme.com' }));
    expect(await screen.findByText('Wait a minute before checking again.')).toBeInTheDocument();
    api.set(CHECK, domain('acme.com'));
    api.set(PATH, { items: [domain('acme.com')] });
    await userEvent.click(screen.getByRole('button', { name: 'Check now: acme.com' }));
    expect(await screen.findByRole('button', { name: 'Check again: acme.com' })).toBeInTheDocument();
    expect(api.to(CHECK)[1]!.body).toEqual({ domain: 'acme.com' });
    expect(checksOf(domain('x.com', { spf: undefined }))).toEqual([]);
  });

  it('says what to do first when there is no domain', async () => {
    open({ items: [] });
    expect(await screen.findByText(/No domain yet/)).toBeInTheDocument();
  });

  it('says when it does not load', async () => {
    const api = open({ status: 403, body: { error: 'Only owners and admins can do this.' } });
    expect(await screen.findByText('Only owners and admins can do this.')).toBeInTheDocument();
    api.set(PATH, { items: [] });
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/No domain yet/)).toBeInTheDocument();
  });
});
