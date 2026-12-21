import { describe, expect, it } from 'vitest';
import { CompletedWorkoutSummary } from '@/history/history.models';
import { PlannedWorkout } from '@/plan/plan.models';
import { calendarEntries, entryWorkoutId, isMovable, moveToDay } from './calendar.models';

const today = new Date(2026, 11, 6).getTime();

const plan = (id: number, plannedFor: number, rides: CompletedWorkoutSummary[] = []) =>
  ({
    id,
    plannedFor,
    workoutId: 10 + id,
    workoutName: 'Sweet spot',
    workoutInLibrary: true,
    workoutBuiltIn: null,
    note: null,
    createdAt: 0,
    intervalsEventId: null,
    rides,
  }) satisfies PlannedWorkout;

const ride = (id: number, plannedWorkoutId: number | null) =>
  ({
    id,
    startedAt: today + 3_600_000,
    workoutId: 20 + id,
    plannedWorkoutId,
  }) as CompletedWorkoutSummary;

describe('isMovable', () => {
  it('moves a planned and a missed plan', () => {
    const [planned, missed] = calendarEntries(
      [plan(1, today + 86_400_000), plan(2, today - 86_400_000)],
      [],
      today
    ).sort((a, b) => b.at - a.at);
    expect(isMovable(planned)).toBe(true);
    expect(isMovable(missed)).toBe(true);
  });

  it('keeps a done plan and a ride on their day', () => {
    const entries = calendarEntries([plan(1, today, [ride(5, 1)])], [ride(6, null)], today);
    expect(entries.map(isMovable)).toEqual([false, false]);
  });
});

describe('entryWorkoutId', () => {
  it("is the plan's or the ride's workout", () => {
    const entries = calendarEntries([plan(1, today)], [ride(6, null)], today);
    expect(entries.map(entryWorkoutId)).toEqual([11, 26]);
  });
});

describe('moveToDay', () => {
  it('keeps the time of day', () => {
    const plannedFor = new Date(2026, 11, 6, 17, 30).getTime();
    expect(moveToDay(plannedFor, new Date(2026, 11, 9).getTime())).toBe(
      new Date(2026, 11, 9, 17, 30).getTime()
    );
  });

  it('keeps midnight across a change to summer time', () => {
    const plannedFor = new Date(2027, 2, 20).getTime();
    expect(new Date(moveToDay(plannedFor, new Date(2027, 2, 30).getTime())).getHours()).toBe(0);
  });
});
