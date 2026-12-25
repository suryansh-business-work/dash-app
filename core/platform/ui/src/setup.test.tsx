import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { currencySymbol, formatValue, moneyLabel, orgCurrency } from './format.ts';
import { applySetup, offered, useChoices, withSetup } from './setup.ts';
import { definition, session } from './test/fixtures.ts';
import { renderPage } from './testing.tsx';
import type { Field, OrgSetup, PortalDefinition } from './types.ts';

const kinds = [{ value: 'shop', label: 'Shop' }, { value: 'farm', label: 'Farm' }];
const withLists: PortalDefinition = {
  ...definition,
  optionLists: [{ id: 'deal-kinds', name: 'Deal kinds', description: 'What a deal is for.', options: kinds }],
  modules: [{
    ...definition.modules[0]!,
    fields: [
      ...definition.modules[0]!.fields,
      { key: 'kind', label: 'Kind', type: 'select', optionList: 'deal-kinds' },
      { key: 'scope', label: 'Scope', type: 'select', optionList: 'deal-kinds', options: [{ value: 'any', label: 'Any' }] },
      { key: 'lost', label: 'Lost', type: 'select', optionList: 'gone' },
      { key: 'fee', label: 'Fee', type: 'currency', currency: 'INR' },
    ],
  }],
};
const setup: OrgSetup = { lists: { 'deal-kinds': [{ value: 'shop', label: 'Store', hidden: true }, { value: 'clinic', label: 'Clinic' }] }, currency: 'AED' };
const field = (d: PortalDefinition, key: string): Field => d.modules[0]!.fields.find((f) => f.key === key)!;
const values = (f: Field) => f.options?.map((o) => o.value);

afterEach(() => applySetup(null));

describe('the definition as an organization uses it', () => {
  it('fills the lists the portal comes with when the organization changed nothing', () => {
    const d = withSetup(withLists, null);
    expect(values(field(d, 'kind'))).toEqual(['shop', 'farm']);
    expect(values(field(d, 'scope'))).toEqual(['any', 'shop', 'farm']);
    expect(values(field(d, 'lost'))).toEqual([]);
    expect(field(d, 'fee').currency).toBe('INR');
    expect(withSetup(definition, undefined).modules).toEqual(definition.modules);
  });

  it('uses the organization\'s own lists and currency', () => {
    const d = withSetup(withLists, setup);
    expect(values(field(d, 'kind'))).toEqual(['shop', 'clinic']);
    expect(field(d, 'fee').currency).toBe('AED');
    // An amount kept in a currency of its own stays in it.
    expect(field(d, 'value').currency).toBe('USD');
  });

  it('adds the organization\'s own fields after the module\'s, in its currency', () => {
    const fields: Field[] = [{ key: 'ownBudget', label: 'Budget', type: 'currency', currency: 'INR' }];
    const d = withSetup(withLists, { ...setup, fields: { [withLists.modules[0]!.id]: fields } });
    expect(d.modules[0]!.fields.at(-1)).toEqual({ ...fields[0], currency: 'AED' });
  });

  it('shows amounts in the currency in use', () => {
    expect(orgCurrency()).toBe('INR');
    expect(moneyLabel('Amount ({currency})')).toBe(`Amount (${currencySymbol('INR')})`);
    applySetup(setup);
    expect(orgCurrency()).toBe('AED');
    expect(formatValue(5, 'currency')).toBe(formatValue(5, 'currency', 'AED'));
    applySetup(undefined);
    expect(orgCurrency()).toBe('INR');
  });

  it('offers a hidden option only to a record that has it', () => {
    const kind = field(withSetup(withLists, setup), 'kind');
    expect(offered(kind).map((o) => o.value)).toEqual(['clinic']);
    expect(offered(kind, ['shop']).map((o) => o.value)).toEqual(['shop', 'clinic']);
    expect(offered({ key: 'x', label: 'X', type: 'select' })).toEqual([]);
  });
});

function Probe({ module = 'deals', name = 'kind' }: Readonly<{ module?: string; name?: string }>) {
  const c = useChoices(module, name);
  const show = {
    all: c.options.map((o) => o.value), offered: c.offered().map((o) => o.value), withShop: c.offered('shop').map((o) => o.value),
    labels: [c.label('shop'), c.label('zoo'), c.label(null)], start: [c.initial('clinic'), c.initial('shop')],
  };
  return <output>{JSON.stringify(show)}</output>;
}

describe('useChoices', () => {
  const org = { ...session.orgs[0]!, setup };

  it('names, offers and starts from the organization\'s choices', () => {
    renderPage(<Probe />, { definition: withLists, session: { ...session, orgs: [org] } });
    expect(JSON.parse(screen.getByRole('status').textContent!)).toEqual({
      all: ['shop', 'clinic'], offered: ['clinic'], withShop: ['shop', 'clinic'], labels: ['Store', 'zoo', ''], start: ['clinic', 'clinic'],
    });
  });

  it('has nothing to offer for a field the portal does not have', () => {
    renderPage(<Probe module="none" />, { definition: withLists });
    expect(JSON.parse(screen.getByRole('status').textContent!)).toMatchObject({ all: [], labels: ['shop', 'zoo', ''], start: ['clinic', 'shop'] });
  });
});
