// One owner per capability. catalog/capabilities.json names, for what several portals need (customers, stock, delivery…),
// the one module that keeps the truth, and the portals that still hold a module of the same id for their own work.

const KEYS = ['id', 'name', 'owner', 'copies'];

/** Problems of the list, given every portal's definition by id. */
export function checkCapabilities(list, portals) {
  const problems = [];
  const fail = (id, message) => problems.push(`capability ${id}: ${message}`);
  const ids = new Set();
  const owners = new Map();
  for (const c of list) {
    if (!/^[a-z][a-z-]{1,40}$/.test(c.id ?? '') || ids.has(c.id)) fail(c.id, 'needs a kebab id of its own (one owner each)');
    ids.add(c.id);
    if (!c.name) fail(c.id, 'name is required');
    for (const k of Object.keys(c)) if (!KEYS.includes(k)) fail(c.id, `unknown property ${k}`);
    const [portal, module] = String(c.owner).split('/');
    if (owners.has(c.owner)) fail(c.id, `${c.owner} already owns ${owners.get(c.owner)}`);
    owners.set(c.owner, c.id);
    const has = (p) => portals.get(p)?.modules.some((m) => m.id === module);
    if (!has(portal)) { fail(c.id, `its owner ${c.owner} is not a module of a portal`); continue; }
    const copies = c.copies ?? [];
    for (const p of copies) if (p === portal || !has(p)) fail(c.id, `${p} has no copy of ${module}; take it off the list`);
    for (const p of portals.keys()) {
      if (p !== portal && has(p) && !copies.includes(p)) fail(c.id, `${p}/${module} is a second owner; use the events of ${c.owner}, or give the module a name of its own`);
    }
  }
  return problems;
}
