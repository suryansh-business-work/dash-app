/** The portal's own pages, by the id of their section in portal.json. */
import type { CustomSections } from '@dashapp/platform-ui';
import { Bugs } from './Bugs.tsx';
import { Cases } from './Cases.tsx';
import { Ci } from './Ci.tsx';
import { Code } from './Code.tsx';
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

export const custom: CustomSections = {
  overview: Overview,
  quality: Quality,
  runs: Runs,
  scenarios: Scenarios,
  flaky: Flaky,
  speed: Speed,
  code: Code,
  inventory: Inventory,
  ci: Ci,
  cases: Cases,
  'manual-runs': ManualRuns,
  e2e: E2e,
  'e2e-settings': E2eSettings,
  stress: Stress,
  'stress-settings': StressSettings,
  bugs: Bugs,
  screens: Screens,
  settings: Settings,
};
