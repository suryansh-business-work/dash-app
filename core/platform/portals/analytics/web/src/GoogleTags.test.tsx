import type { PortalRecord } from '@dashapp/platform-ui';
import { mockApi, record } from '@dashapp/platform-ui/testing';
import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { emptyPage, M, member, show, toast } from './fixtures.ts';
import { GoogleTags } from './GoogleTags.tsx';

const site = (id: string, values: object): PortalRecord => record({ name: id, kind: 'website', status: 'active', ...values }, { id, version: 3 });
const shop = site('Shop', { domain: 'shop.test' });
const list = (items: PortalRecord[]) => ({ ...emptyPage, items, total: items.length });
const change = async (name: string) => userEvent.click(await screen.findByRole('button', { name: `Change the Google tag of ${name}` }));

describe('GoogleTags', () => {
  it('lists websites and whether each loads its tag', async () => {
    mockApi({ [`GET ${M}/sources`]: list([
      shop, site('Blog', { kind: 'web-app', googleTag: 'G-BLOG1', googleTagOn: true }), site('Old', { googleTag: 'G-OLD11', googleTagOn: true, status: 'paused' }), site('App', { kind: 'ios-app' }),
    ]) });
    show(<GoogleTags title="Google tags" />, member);
    expect(await screen.findByRole('row', { name: 'Shop — Off' })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: 'Blog G-BLOG1 On' })).toBeInTheDocument();
    expect(screen.getByRole('row', { name: 'Old G-OLD11 Paused with its source' })).toBeInTheDocument();
    expect(screen.queryByText('App')).not.toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
  });

  it('sets a tag, checked first, and keeps the rest of the source', async () => {
    const api = mockApi({ [`GET ${M}/sources`]: list([shop]), [`PUT ${M}/sources/Shop`]: shop });
    show(<GoogleTags title="Google tags" />);
    await change('Shop');
    const dialog = await screen.findByRole('dialog', { name: 'Google tag of Shop' });
    const save = () => userEvent.click(within(dialog).getByRole('button', { name: 'Save tag' }));
    await userEvent.click(within(dialog).getByLabelText('Load it on the site'));
    await save();
    expect(await within(dialog).findByText('Write the tag’s id first')).toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText('Tag id'), 'UA-1');
    expect(await within(dialog).findByText(/as Google shows it/)).toBeInTheDocument();
    await userEvent.clear(within(dialog).getByLabelText('Tag id'));
    await userEvent.type(within(dialog).getByLabelText('Tag id'), 'g-ab12cd34ef');
    await save();
    await toast('Shop loads the Google tag within an hour.');
    expect(api.to(`PUT ${M}/sources/Shop`)[0]!.body).toEqual({ version: 3, values: { name: 'Shop', kind: 'website', status: 'active', domain: 'shop.test', googleTag: 'G-AB12CD34EF', googleTagOn: true } });
  });

  it('takes a tag off, or leaves it', async () => {
    const on = site('Shop', { googleTag: 'G-AB12', googleTagOn: true });
    const api = mockApi({ [`GET ${M}/sources`]: list([on]), [`PUT ${M}/sources/Shop`]: on });
    show(<GoogleTags title="Google tags" />);
    await change('Shop');
    await userEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(api.to(`PUT ${M}/sources/Shop`)).toHaveLength(0);
    await change('Shop');
    await userEvent.click(await screen.findByLabelText('Load it on the site'));
    await userEvent.click(screen.getByRole('button', { name: 'Save tag' }));
    await toast('Shop does not load a Google tag.');
  });

  it('leads to the setup while there is no website', async () => {
    mockApi({ [`GET ${M}/sources`]: list([]) });
    show(<GoogleTags title="Google tags" />);
    expect(await screen.findByRole('link', { name: 'Add one under Tracking setup.' })).toHaveAttribute('href', '/o/acme/tracking');
  });
});
