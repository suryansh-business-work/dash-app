// What a new portal has to be added to, as pure functions on the text of each file (scripts/new-portal.mjs reads and
// writes them). Every function adds only what is missing, so running it again changes nothing.

const SLUG = /^[a-z][a-z0-9]{1,20}$/;

/** The text around `mark`, with `add` put right before it. */
function before(text, mark, add) {
  const at = text.indexOf(mark);
  if (at < 0) throw new Error(`Cannot find ${JSON.stringify(mark)}`);
  return text.slice(0, at) + add + text.slice(at);
}

/** The text with the part matched by `pattern` replaced; stops when the file no longer looks as expected. */
function change(text, pattern, make) {
  if (!pattern.test(text)) throw new Error(`Cannot find ${pattern}`);
  return text.replace(pattern, make);
}

/** A catalog entry for a new portal, on the next free port. */
export function newApp(catalog, { id, name, group, summary }) {
  if (!SLUG.test(id ?? '')) throw new Error('The id is 2 to 21 lowercase letters and digits.');
  if (catalog.apps.some((a) => a.id === id)) throw new Error(`${id} is already in the catalog.`);
  if (!name || !summary) throw new Error('A name and a summary are needed.');
  if (!catalog.groups.some((g) => g.id === group)) throw new Error(`Group: ${catalog.groups.map((g) => g.id).join(', ')}.`);
  return { id, name, group, icon: id, port: Math.max(...catalog.apps.map((a) => a.port)) + 1, summary };
}

/** catalog/apps.json keeps one line per portal. */
export function addToCatalog(text, app) {
  const fields = Object.entries(app).map(([k, v]) => `${JSON.stringify(k)}: ${JSON.stringify(v)}`).join(', ');
  return change(text, / \}\n {2}\]\n\}\s*$/, () => ` },\n    { ${fields} }\n  ]\n}\n`);
}

/** Adds the words of `want` that the space-separated list lacks. */
const grown = (list, want) => [...list.split(' '), ...want.filter((w) => !list.split(' ').includes(w))].join(' ');

/** The places outside the portal's own folder: path (from core/) to what it becomes for these catalog apps. */
export const PLACES = {
  'platform/docker-bake.hcl': (text, apps) => change(text, /(variable "PORTALS" \{\n {2}default = ")(.*)("\n)/, (_, a, list, z) => {
    const ids = JSON.parse(list.replaceAll('\\"', '"'));
    const all = [...ids, ...apps.map((p) => p.id).filter((id) => !ids.includes(id))];
    return a + `[${all.map((id) => `"${id}"`).join(', ')}]`.replaceAll('"', '\\"') + z;
  }),
  'dashapp/deploy/deploy.sh': (text, apps) => change(text, /^PORTALS="(.*)"$/m, (_, list) => `PORTALS="${grown(list, apps.map((p) => p.id))}"`),
  'dashapp/deploy/ci-deploy.sh': (text, apps) => change(text, /^PLATFORM_PORTS="(.*)"$/m, (_, list) => `PLATFORM_PORTS="${grown(list, apps.map((p) => String(p.port)))}"`),
  'dashapp/deploy/docker-compose.yml': (text, apps) => apps.filter((p) => !text.includes(`\n  portal-${p.id}:\n`)).reduce((t, p) => before(t, '  # Workers of the platform (core/platform/workers)',
    `  portal-${p.id}:\n    <<: *portal\n    image: suryanshbusiness/dashapp-portal-${p.id}:\${IMAGE_TAG:-latest}\n    env_file: platform/${p.id}.env\n    ports:\n      - "127.0.0.1:${p.port}:8080"\n\n`), text),
  'dashapp/deploy/nginx/platform.conf': (text, apps) => {
    const missing = apps.filter((p) => !text.includes(`  ${p.id}.dashapp.cloud ${p.port};`));
    const map = change(text, /(map \$host \$dashapp_portal_port \{[^}]*)\}/, (_, body) => `${body}${missing.map((p) => `  ${p.id}.dashapp.cloud ${p.port};\n`).join('')}}`);
    return change(map, /^( {2}server_name )(.*);$/m, (_, a, hosts) => `${a}${grown(hosts, apps.map((p) => `${p.id}.dashapp.cloud`))};`);
  },
  'dashapp/docs/DNS.md': (text, apps) => change(text, /((?:^\| A \| `[^`]+` \| `[^`]+` \|\n)+)(?=\n## Mail for Mailflare)/m, (rows) => {
    const ip = /\| `([\d.]+)` \|\n$/.exec(rows)[1];
    return rows + apps.filter((p) => !rows.includes(`| \`${p.id}\` |`)).map((p) => `| A | \`${p.id}\` | \`${ip}\` |\n`).join('');
  }),
  'dashapp/README.md': (text, apps) => change(text, /\((\d+) hosts: ([a-z0-9, ]+)\)/, (_, _n, list) => {
    const ids = list.split(', ');
    const all = [...ids, ...apps.map((p) => p.id).filter((id) => !ids.includes(id))];
    return `(${all.length} hosts: ${all.join(', ')})`;
  }),
};

/** A definition to start from: one module, one figure, one chart. It passes every check, so the portal runs at once. */
export function starter(app) {
  return {
    id: app.id,
    name: app.name,
    description: app.summary,
    modules: [{
      id: 'items', name: 'Items', singular: 'Item', description: `What the ${app.name} portal keeps.`,
      titleField: 'name', defaultSort: { field: 'createdAt', dir: 'desc' },
      fields: [
        { key: 'name', label: 'Name', type: 'text', required: true, list: true, search: true },
        { key: 'active', label: 'Active', type: 'boolean', defaultValue: true, list: true, filter: true },
      ],
    }],
    kpis: [{ id: 'items', label: 'Items', module: 'items', kind: 'count', format: 'number', hint: 'All items', featured: true }],
    widgets: [{ id: 'new-items', title: 'New items', module: 'items', kind: 'trend', field: 'createdAt', chart: 'line', description: 'Added per day, last 30 days.', featured: true }],
    sections: [{ id: 'overview', label: 'Overview', kind: 'overview' }, { id: 'items', label: 'Items', kind: 'module', module: 'items' }],
  };
}
