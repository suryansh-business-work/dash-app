// Which parts of DashApp a set of changed files touches: what has to be tested and which images have to be built.
// Pure functions; core/ci/affected.mjs reads git and GitHub around them.

/** Files that change nothing that is tested or shipped. */
const IGNORED = [/(^|\/)README\.md$/, /^core\/platform\/docs\//, /^core\/dashapp\/(docs|video)\//, /^core\/dashapp\/(app|README)\.md$/];
const CI = [/^core\/ci\//, /^\.github\/workflows\/dashapp-deploy\.yml$/];
/** Changes every portal's server is built from. */
const ALL_SERVERS = [/^core\/platform\/engine\//, /^core\/platform\/sdui\/rust\//, /^core\/platform\/catalog\//, /^core\/platform\/Cargo\.(toml|lock)$/];
/** Changes every portal's web app is built from. */
const ALL_WEBS = [/^core\/platform\/ui\//, /^core\/platform\/sdui\/web\//, /^core\/platform\/package(-lock)?\.json$/, /^core\/platform\/scripts\//];
const ALL_IMAGES = [/^core\/platform\/(Dockerfile[^/]*|docker-bake\.hcl|\.dockerignore)$/];

const any = (patterns, files) => files.some((f) => patterns.some((p) => p.test(f)));
const under = (dir, files) => files.some((f) => f.startsWith(dir));

/** The portals whose own folder changed. */
function changedPortals(files, portals) {
  return portals.filter((id) => under(`core/platform/portals/${id}/`, files));
}

/**
 * @param {string[] | null} changed files changed since the last green commit; null when there is none (everything runs)
 * @param {string[]} portals every portal id
 * @param {string[]} workers every worker id (core/platform/workers/<id>); their Rust units are "worker-<id>"
 */
export function affected(changed, portals, workers = []) {
  const all = changed === null;
  const files = (changed ?? []).filter((f) => !IGNORED.some((p) => p.test(f)));
  const ci = all || any(CI, files);
  const own = changedPortals(files, portals);
  const ownWorkers = workers.filter((id) => under(`core/platform/workers/${id}/`, files));
  const units = (ids) => ids.map((id) => `worker-${id}`);
  const servers = all || any(ALL_SERVERS, files);
  const webs = all || any(ALL_WEBS, files);
  const catalog = any([/^core\/platform\/catalog\//], files);
  const api = all || under('core/dashapp/server/', files);
  const website = all || under('core/dashapp/website/', files);
  const sso = all || catalog || under('core/portal/', files);
  const deploy = all || under('core/dashapp/deploy/', files);
  const client = all || own.includes('client') || any([/^core\/platform\/sdui\//], files);
  const laundry = all || under('core/platform/portals/laundry/app/', files) || any([/^core\/platform\/sdui\//], files);
  const capture = all || under('core/platform/services/meeting-capture/', files);
  const tracker = all || under('core/platform/portals/tracker/app/', files) || any([/^core\/platform\/sdui\/kotlin\//], files);

  const images = servers || webs || any(ALL_IMAGES, files) ? [...portals] : own;
  // A worker has no web app: only what its server is built from rebuilds it.
  const workerImages = servers || any(ALL_IMAGES, files) ? [...workers] : ownWorkers;

  return {
    tests: {
      api: ci || api,
      website: ci || website,
      sso: ci || sso,
      client_app: ci || client,
      laundry_app: ci || laundry,
      tracker_app: ci || tracker,
      meeting_capture: ci || capture,
      infra: ci || deploy || catalog || under('core/infra/', files),
      rust: ci || servers ? ['engine', ...portals, ...units(workers)] : [...own, ...units(ownWorkers)],
      web: ci || webs ? ['ui', ...portals] : own,
    },
    images: {
      api,
      website,
      sso,
      portals: images,
      workers: workerImages,
    },
    e2e: ci || api || website || deploy,
    // In a browser: the portals with a new image, and every portal when the tests themselves changed.
    portal_e2e: ci || under('core/platform/e2e/', files) ? [...portals] : images,
  };
}

/** Splits units over at most `max` runners, the heavy ones first, always onto the least loaded runner. */
export function shards(units, max, weightOf = () => 1, perShard = 3) {
  const total = units.reduce((sum, u) => sum + weightOf(u), 0);
  const count = Math.min(max, Math.max(units.length ? 1 : 0, Math.ceil(total / perShard)));
  const bins = Array.from({ length: count }, () => ({ load: 0, units: [] }));
  for (const unit of [...units].sort((a, b) => weightOf(b) - weightOf(a))) {
    const bin = bins.reduce((least, b) => (b.load < least.load ? b : least));
    bin.units.push(unit);
    bin.load += weightOf(unit);
  }
  return bins.filter((b) => b.units.length).map((b, i) => ({ name: String(i + 1), units: b.units.join(' ') }));
}
