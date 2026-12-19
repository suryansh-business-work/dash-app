#!/usr/bin/env node
// Waits until SonarQube has processed the scan, then writes the gate and the open issues to $REPORT_DIR/sonar.json.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import process from 'node:process';

const { SONAR_HOST_URL: host, SONAR_TOKEN: token, REPORT_DIR } = process.env;
const headers = { Authorization: `Basic ${Buffer.from(`${token}:`).toString('base64')}` };
/** Asks the server; one that does not answer for a moment is asked again. */
async function api(path, tries = 4) {
  let res;
  try {
    res = await fetch(`${host}/api/${path}`, { headers, signal: AbortSignal.timeout(30_000) });
  } catch (error) {
    if (tries === 1) throw error;
    await new Promise((done) => setTimeout(done, 15_000));
    return api(path, tries - 1);
  }
  if (!res.ok) throw new Error(`SonarQube answered ${res.status} to ${path.split('?')[0]}`);
  return res.json();
}

const task = Object.fromEntries(readFileSync('.scannerwork/report-task.txt', 'utf8').split('\n').filter(Boolean).map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
let analysis = null;
for (let i = 0; i < 90 && !analysis; i += 1) {
  const { task: t } = await api(`ce/task?id=${task.ceTaskId}`);
  if (t.status === 'SUCCESS') analysis = t.analysisId;
  else if (['FAILED', 'CANCELED'].includes(t.status)) throw new Error(`SonarQube could not process the scan: ${t.errorMessage ?? t.status}`);
  else await new Promise((done) => setTimeout(done, 10_000));
}
if (!analysis) throw new Error('SonarQube is still working on the scan after 15 minutes.');

const gate = (await api(`qualitygates/project_status?analysisId=${analysis}`)).projectStatus.status;
const { component } = await api(`measures/component?component=${task.projectKey}&metricKeys=bugs,vulnerabilities,security_hotspots,code_smells`);
const of = (key) => Number(component.measures.find((m) => m.metric === key)?.value ?? 0);
const result = { kind: 'sonar', gate, bugs: of('bugs'), vulnerabilities: of('vulnerabilities'), hotspots: of('security_hotspots'), smells: of('code_smells') };
console.log(result);
writeFileSync(join(REPORT_DIR, 'sonar.json'), JSON.stringify(result));
