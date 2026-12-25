import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { orgApps } from './orgApps.ts';
import type { Catalog } from './shared.tsx';

const catalog = JSON.parse(fs.readFileSync(new URL('../../../../platform/catalog/apps.json', import.meta.url), 'utf8')) as Catalog;
const at = (id: string) => ({ id, name: `My ${id}`, url: `https://${id}.example.test/o/duncit` });

test('apps come in the catalog\'s groups and order, with description and the organization\'s address', () => {
  const [first, second] = [catalog.apps[0]!, catalog.apps[1]!];
  const sections = orgApps([at(second.id), at(first.id)], catalog);
  const items = sections.flatMap((section) => section.items);
  assert.deepEqual(items.map((item) => item.id), [first.id, second.id]);
  assert.deepEqual(items[0], { id: first.id, icon: first.icon, name: `My ${first.id}`, summary: first.summary, url: at(first.id).url });
  assert.equal(sections[0]!.name, catalog.groups.find((group) => group.id === first.group)?.name);
});

test('every app of the catalog is listed once, with a description', () => {
  const items = orgApps(catalog.apps.map((app) => at(app.id)), catalog).flatMap((section) => section.items);
  assert.equal(items.length, catalog.apps.length);
  assert.equal(new Set(items.map((item) => item.id)).size, items.length);
  assert.deepEqual(items.filter((item) => !item.summary), []);
});

test('a portal the catalog does not know, or all without a catalog, still shows', () => {
  assert.deepEqual(orgApps([at('unknown')], catalog), [{ id: 'other', name: 'Apps', items: [{ ...at('unknown'), icon: 'unknown', summary: '' }] }]);
  assert.deepEqual(orgApps([at('crm')], null)[0]!.items.map((item) => item.id), ['crm']);
  assert.deepEqual(orgApps([], catalog), []);
});
