import { describe, expect, it } from 'vitest';
import { change, duration, percent } from './api.ts';
import { Cases } from './Cases.tsx';
import { Ci } from './Ci.tsx';
import { Bugs } from './Bugs.tsx';
import { Code } from './Code.tsx';
import { custom } from './custom.tsx';
import { definition } from './fixtures.ts';
import { E2e } from './E2e.tsx';
import { E2eSettings } from './E2eSettings.tsx';
import { Flaky } from './Flaky.tsx';
import { Inventory } from './Inventory.tsx';
import { ManualRuns } from './ManualRuns.tsx';
import { Overview } from './Overview.tsx';
import { Quality } from './Quality.tsx';
import { Runs } from './Runs.tsx';
import { Scenarios } from './Scenarios.tsx';
import { Screens } from './Screens.tsx';
import { Settings } from './Settings.tsx';
import { Speed } from './Speed.tsx';
import { Stress } from './Stress.tsx';
import { StressSettings } from './StressSettings.tsx';

describe('custom sections', () => {
  it('gives every custom section of portal.json its page', () => {
    expect(custom).toEqual({
      overview: Overview, quality: Quality, runs: Runs, scenarios: Scenarios, flaky: Flaky, speed: Speed, code: Code, inventory: Inventory, ci: Ci, cases: Cases, 'manual-runs': ManualRuns, e2e: E2e, 'e2e-settings': E2eSettings, stress: Stress, 'stress-settings': StressSettings, bugs: Bugs, screens: Screens, settings: Settings,
    });
    expect(definition.sections.filter((s) => s.kind === 'custom' || s.kind === 'overview').map((s) => s.id)).toEqual(Object.keys(custom));
  });
});

describe('figures', () => {
  it('writes percentages, durations and changes for people', () => {
    expect([percent(null), percent(undefined), percent(88.888), percent(100)]).toEqual(['—', '—', '88.9%', '100%']);
    expect([null, 320.4, 12_430, 185_000].map(duration)).toEqual(['—', '320 ms', '12.4 s', '3 min 5 s']);
    expect([null, 0, 3, -2].map((n) => change(n, String))).toEqual(['—', 'No change', '+3', '−2']);
  });
});
