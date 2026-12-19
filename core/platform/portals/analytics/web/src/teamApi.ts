/** What the server answers about people's monthly targets and the growth planner. */

export type Goal = { id: string; title: string; description: string; target: number | null; unit: string };
export type Outcome = { goal: string; reached: number | null; note: string };
export type Step = { did: string; by: string; at: string; note: string };

export type TeamTarget = {
  id: string;
  version: number;
  person: string;
  name: string;
  /** `YYYY-MM`. */
  month: string;
  goals: Goal[];
  notes: string;
  status: 'assigned' | 'submitted' | 'reviewed';
  report: { percent: number; outcomes: Outcome[]; comment: string; at: string; times: number } | null;
  review: { percent: number; comment: string; by: string; at: string } | null;
  history: Step[];
  assignedBy: string;
  updatedAt: string;
  /** What counts as done: the review's figure, else the person's own. */
  percent: number | null;
  /** The report is asked for now. */
  due: boolean;
  mayChange: boolean;
  mayReport: boolean;
  mayReview: boolean;
  mayReopen: boolean;
  mayDelete: boolean;
};
export type TargetsAnswer = { targets: TeamTarget[]; usedGoals: Array<{ title: string; unit: string }> };
export type Reminders = { enabled: boolean; daysBefore: number; daysAfter: number };

export type Unit = 'number' | 'money' | 'percent';
export type Result = { key: string; label: string; unit: Unit; note: string; main: boolean; value: number | null; formula: string };
export type PlanChart = { title: string; kind: 'year' | 'compare'; unit: Unit; lines: Array<{ key: string; label: string; points: Array<number | null> }> };
export type Calculated = { results: Result[]; charts: PlanChart[] };

export type ModelInput = { key: string; label: string; unit: Unit; value: number; hint: string };
export type ModelResult = { key: string; label: string; unit: Unit; formula: string; note: string; main: boolean };
export type ModelChart = { title: string; kind: 'year' | 'compare'; of: string[]; start: string };
export type ModelBody = { name: string; description: string; inputs: ModelInput[]; results: ModelResult[]; charts: ModelChart[] };
export type PlannerModel = ModelBody & { id: string; version: number; ready: boolean; mayChange: boolean };
export type ModelsAnswer = { models: PlannerModel[]; mayAdd: boolean };

export type PlanRow = {
  id: string;
  version: number;
  name: string;
  notes: string;
  currency: string;
  modelId: string;
  modelName: string;
  madeBy: string;
  createdAt: string;
  updatedAt: string;
  updatedBy: string;
  mayChange: boolean;
  main: Result[];
};
export type Plan = Omit<PlanRow, 'main'> & Calculated & { model: ModelBody; values: Record<string, number> };
export type PlansAnswer = { plans: PlanRow[] };

export type TargetsSummary = {
  month: string;
  /** The viewer's own targets whose report is due. */
  owed: TeamTarget[];
  /** For owners and admins. */
  team: {
    people: number;
    targets: number;
    assigned: number;
    submitted: number;
    reviewed: number;
    averagePercent: number | null;
    waiting: number;
    reportsDue: number;
    queue: TeamTarget[];
    plans: { count: number; latest: PlanRow | null };
  } | null;
};
