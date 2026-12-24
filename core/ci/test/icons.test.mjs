import assert from 'node:assert/strict';
import { test } from 'node:test';
import { iconsPage, symbol } from '../../platform/scripts/icons.mjs';

const catalog = { superadmin: { name: 'Super-admin' }, groups: [{ id: 'g', name: 'Growth' }], apps: [{ id: 'crm', name: 'C & M', group: 'g', icon: 'crm' }] };
const icons = { gradients: { a: ['#111', '#222'], b: ['#333', '#444'] }, icons: { crm: [['a', 'M0 0h9']], superadmin: [['bs', 'M1 1h2', 2]] } };

test('a cut-out hides what was drawn before it, not what comes after', () => {
  const svg = symbol('x', [['a', 'M1'], ['k', 'M2'], ['bs', 'M3', 1.5]]);
  assert.match(svg, /<mask id="x-m1".*<path d="M2" fill="#000"\/><\/mask><g mask="url\(#x-m1\)"><path d="M1" fill="url\(#layer-a\)"\/><\/g><path d="M3" fill="none" stroke="url\(#layer-b\)" stroke-width="1.5"/);
});

test('every portal is there in light and dark, and nothing is fetched', () => {
  const page = iconsPage(catalog, icons);
  assert.equal(page.match(/<use href="#crm"\/><\/svg>C &#38; M</g).length, 2);
  assert.equal(page.match(/>Super-admin</g).length, 2);
  assert.doesNotMatch(page, /https?:|src=|@import|<script/);
});
