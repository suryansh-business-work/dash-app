import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkEvents, eventsOf, eventsPage, fits, sentIn } from '../../platform/scripts/lib/events.mjs';
import { source, tokens } from '../../platform/scripts/lib/rust.mjs';

const rust = (files) => source(new Map(Object.entries(files).map(([name, text]) => [name, { text, words: tokens(text) }])));
const part = (id, hears = [], special = []) => ({ id, name: id, modules: [{ id: 'deals', name: 'Deals' }], special, hears: hears.map((on) => ({ on, does: 'own code' })) });

test('bindings fit as RabbitMQ fits them', () => {
  assert.ok(fits('crm.*.created', 'crm.deals.created'));
  assert.ok(fits('crm.#', 'crm.deals.created') && fits('#', 'crm.deals.created'));
  assert.ok(fits('a.texts-*.snapshot', 'a.texts-crm.snapshot') && fits('a.texts.snapshot', 'a.*.snapshot'));
  assert.ok(!fits('crm.*', 'crm.deals.created') && !fits('crm.deals.updated', 'crm.deals.created'));
});

test('what fn bindings returns is worked out from the Rust', () => {
  const s = rust({
    main: `impl Extension for X { fn bindings(&self) -> Vec<String> {
      let mut all = vec!["a.b.created".into()]; // a list
      all.extend(hear::bindings()); all.push(format!("*{}", hear::END));
      all.extend(hear::SOURCES.iter().map(|s| s.on).flat_map(|on| ["created", "updated"].map(|did| format!("{on}.{did}"))));
      all } }`,
    hear: `pub const END: &str = ".seen.updated"; const PAIRS: [(&str, u8); 1] = [("c.d.", 1)];
      const REST: Source = Source { on: "", kind: 1 };
      pub const SOURCES: [Source; 1] = [Source { on: "e.f", ..REST }];
      pub fn bindings() -> impl Iterator<Item = String> { PAIRS.into_iter().map(|(kind, _)| format!("{kind}*")) }`,
  });
  assert.deepEqual([...s.value('bindings', 'main')()], ['a.b.created', 'c.d.*', '*.seen.updated', 'e.f.created', 'e.f.updated']);
});

test('bindings that cannot be read are an error, not a guess', () => {
  const s = rust({ main: 'fn bindings(&self) -> Vec<String> { vec![NOWHERE.to_owned()] }' });
  assert.throws(() => s.value('bindings', 'main')());
});

test('events are found where Rust sends them, and not where it only looks at a name', () => {
  const s = rust({
    main: `const ASK: &str = "shop.asks.created"; const HEARD: &str = "other.news.created";
      fn a() { Envelope::new(ASK, "shop"); if matches!(k, "shop.looked.created") {} text.starts_with("shop.seen.created"); PromptDef::new("shop.mail.write"); }
      async fn publish(r: &R, what: &str) { let ev = Envelope::new(&format!("shop.{what}.created"), 1); }
      fn b() { publish(r, "bugs"); let kind = format!("{portal}.answers.created"); match x { A => "shop.pays.updated", } }`,
  });
  assert.deepEqual([...sentIn(s)].sort(), ['shop.asks.created', 'shop.bugs.created', 'shop.pays.updated', '~.answers.created']);
});

test('an event nobody sends is found, also behind a wildcard; the super-admin sends its own', () => {
  const outside = { 'superadmin.#': 'sent elsewhere' };
  const lost = (...hears) => checkEvents([part('crm', hears, ['crm.mails.created'])], outside).filter((p) => p.startsWith('crm:'));
  assert.deepEqual(lost('crm.deals.updated', 'crm.mails.*', '*.files.created', 'superadmin.#', '#'), []);
  assert.deepEqual(lost('crm.mails.deleted', 'crm.ghosts.*'), ['crm: hears crm.mails.deleted, which nobody sends', 'crm: hears crm.ghosts.*, which nobody sends']);
});

test('the page names modules plainly and says who hears them', () => {
  const parts = [part('crm'), part('hr', ['crm.deals.created', 'crm.deals.updated'])];
  const page = eventsPage(parts);
  assert.match(page, /\| `crm\.deals\.\*` \| Deals \| hr \|/);
  assert.match(page, /\| `crm\.deals\.created`, `\.updated` \| crm \| Deals \| own code \|/);
  assert.ok(eventsOf(parts).some((e) => e.event === 'crm.deals.restored'));
});
