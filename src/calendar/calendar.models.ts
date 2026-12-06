import { CompletedWorkoutSummary } from '@/history/history.models';
import { PlannedWorkout, PlanStatus, planStatus, startOfDay } from '@/plan/plan.models';

/**
 * What the calendar shows: a plan (with the rides ridden for it), or a ride that has none among
 * the plans shown.
 */
export type CalendarEntry =
  | { kind: 'plan'; id: number; at: number; plan: PlannedWorkout; status: PlanStatus }
  | { kind: 'ride'; id: number; at: number; ride: CompletedWorkoutSummary };

export type PlanEntry = Extract<CalendarEntry, { kind: 'plan' }>;

/** A plan's status, or `ridden` for a ride without a plan */
export type EntryStatus = PlanStatus | 'ridden';

/** Which entry the details show */
export type EntrySelection = { kind: CalendarEntry['kind']; id: number };

export const DELETED_WORKOUT = 'Deleted workout';

export const entryStatus = (entry: CalendarEntry): EntryStatus =>
  entry.kind === 'plan' ? entry.status : 'ridden';

export const entryName = (entry: CalendarEntry): string =>
  (entry.kind === 'plan' ? entry.plan.workoutName : entry.ride.workoutName) ?? DELETED_WORKOUT;

/** The workout whose profile an entry shows, null once it is deleted */
export const entryWorkoutId = (entry: CalendarEntry): number | null =>
  entry.kind === 'plan' ? entry.plan.workoutId : entry.ride.workoutId;

/** A plan can be dragged to another day until it is ridden; a ride stays on the day it was. */
export const isMovable = (entry: CalendarEntry): entry is PlanEntry =>
  entry.kind === 'plan' && entry.status !== 'done';

/** `plannedFor` (unix ms) moved to `day` (a local midnight), its time of day kept */
export const moveToDay = (plannedFor: number, day: number): number => {
  const [from, to] = [new Date(plannedFor), new Date(day)];
  return new Date(
    to.getFullYear(),
    to.getMonth(),
    to.getDate(),
    from.getHours(),
    from.getMinutes(),
    from.getSeconds(),
    from.getMilliseconds()
  ).getTime();
};

/**
 * The plans and the rides, the earliest first. A ride ridden for one of the plans is shown with
 * that plan, not on its own.
 */
export const calendarEntries = (
  plans: PlannedWorkout[],
  rides: CompletedWorkoutSummary[],
  startOfToday: number
): CalendarEntry[] => {
  const planIds = new Set(plans.map((plan) => plan.id));
  const entries: CalendarEntry[] = [
    ...plans.map((plan) => ({
      kind: 'plan' as const,
      id: plan.id,
      at: plan.plannedFor,
      plan,
      status: planStatus(plan, startOfToday),
    })),
    ...rides
      .filter((ride) => ride.plannedWorkoutId === null || !planIds.has(ride.plannedWorkoutId))
      .map((ride) => ({ kind: 'ride' as const, id: ride.id, at: ride.startedAt, ride })),
  ];
  return entries.sort((a, b) => a.at - b.at);
};

/** The entries by the local midnight starting their day, each day's the earliest first */
export const entriesByDay = (entries: CalendarEntry[]): Map<number, CalendarEntry[]> => {
  const days = new Map<number, CalendarEntry[]>();
  for (const entry of entries) {
    const day = startOfDay(new Date(entry.at));
    days.set(day, [...(days.get(day) ?? []), entry]);
  }
  return days;
};

export const findEntry = (
  entries: CalendarEntry[],
  selection: EntrySelection | null
): CalendarEntry | undefined =>
  selection === null
    ? undefined
    : entries.find((entry) => entry.kind === selection.kind && entry.id === selection.id);

/** Unix ms of the local midnights of a month's weeks, Monday to Sunday, 5 or 6 rows */
export const monthWeeks = (year: number, month: number): number[][] => {
  const first = new Date(year, month, 1);
  const daysBeforeFirst = (first.getDay() + 6) % 7; // Monday first
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const weekCount = Math.ceil((daysBeforeFirst + daysInMonth) / 7);
  return Array.from({ length: weekCount }, (_, week) =>
    Array.from({ length: 7 }, (_, weekday) =>
      new Date(year, month, 1 - daysBeforeFirst + week * 7 + weekday).getTime()
    )
  );
};

/** The weekdays' short names, Monday first, in the user's language */
export const weekdayNames = (): string[] =>
  Array.from({ length: 7 }, (_, i) =>
    // 2024-01-01 was a Monday.
    new Date(2024, 0, 1 + i).toLocaleDateString(undefined, { weekday: 'short' })
  );

/** h:mm:ss, or m:ss under an hour */
export const formatDuration = (ms: number): string => {
  const seconds = Math.floor(ms / 1000);
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  const mmss = `${String(m).padStart(h > 0 ? 2 : 1, '0')}:${String(s).padStart(2, '0')}`;
  return h > 0 ? `${h}:${mmss}` : mmss;
};

/** h:mm, for a total */
export const formatHoursMinutes = (ms: number): string => {
  const minutes = Math.round(ms / 60_000);
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}`;
};
