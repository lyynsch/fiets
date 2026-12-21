import { CompletedWorkoutSummary } from '@/history/history.models';
import type { BuiltInLink } from '@/library/builtIn.models';

/** `PlannedWorkoutDto` in src-tauri/src/ipc/plan.rs: a plan with the rides ridden for it */
export interface PlannedWorkout {
  id: number;
  /** Unix ms */
  plannedFor: number;
  /** null once the library workout is deleted */
  workoutId: number | null;
  /** The library workout's name, null once it is deleted */
  workoutName: string | null;
  /** False for the plan's own copy of an intervals.icu workout, and once it is deleted */
  workoutInLibrary: boolean;
  /** The built-in workout its workout was made from, its length changeable; null: none */
  workoutBuiltIn: BuiltInLink | null;
  note: string | null;
  /** Unix ms */
  createdAt: number;
  /** The planned workout on intervals.icu it is kept in step with */
  intervalsEventId: number | null;
  /** The earliest first */
  rides: CompletedWorkoutSummary[];
}

export type PlanStatus = 'done' | 'missed' | 'planned';

/** Done once ridden; missed if its day is over without a ride */
export const planStatus = (plan: PlannedWorkout, startOfToday: number): PlanStatus => {
  if (plan.rides.length > 0) {
    return 'done';
  }
  return plan.plannedFor < startOfToday ? 'missed' : 'planned';
};

/** Unix ms of the local midnight starting `date`'s day, `days` later */
export const startOfDay = (date: Date, days = 0): number =>
  new Date(date.getFullYear(), date.getMonth(), date.getDate() + days).getTime();

/** A date input's `YYYY-MM-DD` as the unix ms of that local midnight, null if it isn't one */
export const fromDateInput = (value: string): number | null => {
  const [year, month, day] = value.split('-').map(Number);
  if (!year || !month || !day) {
    return null;
  }
  return new Date(year, month - 1, day).getTime();
};

/** Unix ms as a date input's `YYYY-MM-DD`, in local time */
export const toDateInput = (ms: number): string => {
  const date = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
};
