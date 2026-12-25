/** What to paste into a CI so it sends its results here. The token is always read from the CI's own secrets. */

/** One report with curl, from any CI. */
export const curlResults = (address: string): string => `curl --fail-with-body -X POST "${address}/results" \\
  -H "Authorization: Bearer $TESTS_TOKEN" \\
  --url-query "run=$RUN_ID" \\
  --url-query "kind=unit" \\
  --url-query "branch=$BRANCH" \\
  --url-query "commit=$COMMIT" \\
  --url-query "link=$RUN_URL" \\
  --data-binary @junit.xml`;

export const curlCoverage = (address: string): string => `curl --fail-with-body -X POST "${address}/coverage" \\
  -H "Authorization: Bearer $TESTS_TOKEN" \\
  --url-query "run=$RUN_ID" \\
  --url-query "kind=unit" \\
  --url-query "branch=$BRANCH" \\
  --url-query "commit=$COMMIT" \\
  --data-binary @coverage/lcov.info`;

export const checkToken = (address: string): string => `curl --fail-with-body "${address}/check" -H "Authorization: Bearer $TESTS_TOKEN"`;

/** A step of a GitHub Actions job. It cuts big reports into pieces, so one script fits every size. */
export const githubActions = (address: string, chunkBytes: number): string => `- name: Send test results
  if: always()
  continue-on-error: true
  env:
    TESTS_TOKEN: \${{ secrets.TESTS_TOKEN }}
    TESTS_ADDRESS: ${address}
    TESTS_KIND: unit
    BRANCH: \${{ github.head_ref || github.ref_name }}
    RUN_URL: \${{ github.server_url }}/\${{ github.repository }}/actions/runs/\${{ github.run_id }}
  run: |
    send() {
      [ -f "$2" ] || { echo "No $2 to send"; return 0; }
      dir=$(mktemp -d)
      split -b ${chunkBytes} -d -a 3 "$2" "$dir/piece."
      chunks=$(ls "$dir" | wc -l)
      chunk=0
      for piece in "$dir"/piece.*; do
        chunk=$((chunk + 1))
        curl --fail-with-body --retry 3 -X POST "$TESTS_ADDRESS/$1" \\
          -H "Authorization: Bearer $TESTS_TOKEN" \\
          --url-query "run=$GITHUB_RUN_ID" --url-query "kind=$TESTS_KIND" \\
          --url-query "branch=$BRANCH" --url-query "commit=$GITHUB_SHA" \\
          --url-query "author=$GITHUB_ACTOR" --url-query "link=$RUN_URL" \\
          --url-query "chunk=$chunk" --url-query "chunks=$chunks" \\
          --data-binary @"$piece"
      done
    }
    send results junit.xml
    send coverage coverage/lcov.info`;

/** Counts the tests and mocks of each folder and sends them. */
export const curlInventory = (address: string): string => `folders="src/*/"
tests='\\b(it|test)\\(|#\\[(tokio::)?test\\]|def test_|@Test'
mocks='\\b(vi|jest)\\.(mock|fn|spyOn)\\(|MagicMock|@patch|@Mock|mockall'
count() { grep -rIohE --exclude-dir=node_modules "$2" "$1" | wc -l; }
places=""
for dir in $folders; do
  files=$(find "$dir" -type f -not -path '*/node_modules/*' | wc -l)
  places="$places{\\"name\\":\\"$dir\\",\\"files\\":$((files)),\\"tests\\":$(($(count "$dir" "$tests"))),\\"mocks\\":$(($(count "$dir" "$mocks")))},"
done
echo "{\\"places\\":[\${places%,}]}" | curl --fail-with-body -X POST "${address}/inventory" \\
  -H "Authorization: Bearer $TESTS_TOKEN" \\
  --url-query "branch=$BRANCH" \\
  --url-query "commit=$COMMIT" \\
  --data-binary @-`;

/** What a code scanner found. The scanner's own address and token stay in the CI. */
export const curlQuality = (address: string): string => `curl --fail-with-body -X POST "${address}/quality" \\
  -H "Authorization: Bearer $TESTS_TOKEN" \\
  --url-query "branch=$BRANCH" \\
  --url-query "commit=$COMMIT" \\
  --url-query "link=$RUN_URL" \\
  --data-binary @sonar.json`;

/** The JSON of a code report. Only `gate` or one of the counts is needed. */
export const CODE_REPORT = JSON.stringify({
  tool: 'SonarQube', gate: 'OK', bugs: 0, vulnerabilities: 1, hotspots: 2, smells: 40, duplicationPercent: 1.2, coveragePercent: 88, lines: 52_000, debtMinutes: 240,
  issues: [{ type: 'vulnerability', severity: 'major', message: 'Check who may read this.', rule: 'ts:S1', file: 'src/cart.ts', line: 12, link: 'https://sonar.example.com/issue/1' }],
}, null, 2);

/** What a load test may add to the JSON report. */
export const LOAD_REPORT = JSON.stringify({
  status: 'passed', metrics: { p95Ms: 320, errorRate: 0.4 },
  timeline: { seconds: [0, 10, 20], series: { users: [10, 50, 100], p95Ms: [120, 180, 320] } },
  endpoints: [{ name: 'GET /orders', count: 900, errors: 4, p50Ms: 40, p95Ms: 320, p99Ms: 700 }],
}, null, 2);

/** The JSON a CI may send in place of JUnit XML. */
export const JSON_REPORT = JSON.stringify({
  tests: [
    { name: 'adds the tax', suite: 'cart', file: 'src/cart.test.ts', status: 'passed', durationMs: 12 },
    { name: 'empties the cart', suite: 'cart', status: 'failed', durationMs: 40, message: 'expected 0, got 1', details: 'at src/cart.test.ts:21',
      steps: [{ name: 'Open the cart', status: 'passed' }, { name: 'Press Empty', status: 'failed' }], links: [{ label: 'Video', url: 'https://ci.example.com/video/7' }] },
  ],
  metrics: { p95Ms: 320, errorRate: 0.4, requestsPerSecond: 180 },
}, null, 2);

/** Each value the address takes, and what it is for. */
export const PARAMS: ReadonlyArray<[string, string]> = [
  ['run', "The CI's own number of the run. Sending the same run again updates it and never adds a second one."],
  ['kind', 'One of the kinds under Lists: unit, integration, e2e and so on.'],
  ['branch, commit, author', 'What was tested, and by whom.'],
  ['link', "The run's page in your CI."],
  ['environment, name', 'Where it ran, and a title of your own.'],
  ['part', 'For tests split over several jobs: the name of this job. The parts add up to one run.'],
  ['chunk, chunks', 'For a report too big for one request: which piece this is, and how many there are.'],
];
