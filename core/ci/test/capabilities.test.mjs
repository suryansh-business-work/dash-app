import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkCapabilities } from '../../platform/scripts/lib/capabilities.mjs';

const portal = (...modules) => ({ modules: modules.map((id) => ({ id })) });
const portals = new Map([['shop', portal('stock', 'orders')], ['kitchen', portal('stock')], ['plain', portal()]]);
const stock = { id: 'stock', name: 'Stock', owner: 'shop/stock', copies: ['kitchen'] };

test('one owner with its known copies is fine', () => {
  assert.deepEqual(checkCapabilities([stock], portals), []);
});

test('a second owner is found', () => {
  const [problem, ...more] = checkCapabilities([{ ...stock, copies: undefined }], portals);
  assert.match(problem, /kitchen\/stock is a second owner/);
  assert.equal(more.length, 0);
});

test('an owner or a copy that does not exist is found', () => {
  assert.match(checkCapabilities([{ ...stock, owner: 'plain/stock' }], portals)[0], /not a module of a portal/);
  assert.match(checkCapabilities([{ ...stock, copies: ['kitchen', 'plain'] }], portals)[0], /plain has no copy/);
});

test('ids, names, properties and owners are checked', () => {
  const problems = checkCapabilities([stock, { ...stock, name: '', size: 1 }, { ...stock, id: 'Bad Id' }], portals).join('\n');
  for (const wanted of [/needs a kebab id/, /name is required/, /unknown property size/, /already owns stock/]) assert.match(problems, wanted);
});
